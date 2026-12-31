//! Чтение исходных библиотек: WAV, FLAC, SF3, карты SFZ, архивы 7z и xz.
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

pub type Res<T> = Result<T, String>;

/// Звук как есть: один или два канала.
#[derive(Clone)]
pub struct Pcm {
    pub sr: f32,
    pub ch: Vec<Vec<f32>>,
}

impl Pcm {
    pub fn len(&self) -> usize {
        self.ch[0].len()
    }
}

fn split(data: impl Iterator<Item = f32>, n: usize) -> Vec<Vec<f32>> {
    let keep = n.min(2);
    let mut ch = vec![vec![]; keep];
    for (i, v) in data.enumerate() {
        if i % n < keep {
            ch[i % n].push(if v.is_finite() { v } else { 0.0 });
        }
    }
    let len = ch.iter().map(Vec::len).min().unwrap_or(0);
    ch.iter_mut().for_each(|c| c.truncate(len));
    ch
}

pub fn audio(path: &Path) -> Res<Pcm> {
    let d = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let r = if d.starts_with(b"fLaC") { flac(&d) } else { wav(&d) };
    r.map_err(|e| format!("{}: {e}", path.display()))
}

fn flac(d: &[u8]) -> Res<Pcm> {
    let mut r = claxon::FlacReader::new(Cursor::new(d)).map_err(|e| e.to_string())?;
    let i = r.streaminfo();
    let g = 1.0 / (1u64 << (i.bits_per_sample - 1)) as f32;
    let s: Result<Vec<i32>, _> = r.samples().collect();
    let s = s.map_err(|e| e.to_string())?;
    Ok(Pcm { sr: i.sample_rate as f32, ch: split(s.into_iter().map(|v| v as f32 * g), i.channels as usize) })
}

fn wav(d: &[u8]) -> Res<Pcm> {
    if d.len() < 12 || &d[..4] != b"RIFF" {
        return Err("не WAV".into());
    }
    let u16a = |i: usize| d.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    let u32a = |i: usize| d.get(i..i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (mut at, mut fmt) = (12, None);
    while at + 8 <= d.len() {
        let (size, body) = (u32a(at + 4) as usize, at + 8);
        match &d[at..at + 4] {
            b"fmt " => {
                let tag = if u16a(body) == 0xFFFE { u16a(body + 24) } else { u16a(body) };
                fmt = Some((tag, u16a(body + 2) as usize, u32a(body + 4), u16a(body + 14) as usize));
            }
            b"data" => {
                let (tag, n, sr, bits) = fmt.ok_or("нет описания формата")?;
                let w = bits / 8;
                if n == 0 || w == 0 {
                    return Err("пустой формат".into());
                }
                let b = &d[body..(body + size).min(d.len())];
                let conv = |b: &[u8]| match (tag, bits) {
                    (1, 16) => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
                    (1, 24) => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
                    (1, 32) => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
                    (3, 32) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                    _ => f32::NAN,
                };
                if !matches!((tag, bits), (1, 16 | 24 | 32) | (3, 32)) {
                    return Err(format!("формат {tag}/{bits} не поддерживается"));
                }
                return Ok(Pcm { sr: sr as f32, ch: split(b.chunks_exact(w).map(conv), n) });
            }
            _ => {}
        }
        at = body + size + (size & 1);
    }
    Err("нет звука внутри".into())
}

/// Петля, записанная авторами прямо в WAV.
pub fn wav_loop(path: &Path) -> Option<(usize, usize)> {
    let d = std::fs::read(path).ok().filter(|d| d.starts_with(b"RIFF"))?;
    let u = |i: usize| d.get(i..i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let mut at = 12;
    while at + 8 <= d.len() {
        if &d[at..at + 4] == b"smpl" && u(at + 8 + 28) > 0 {
            return Some((u(at + 8 + 44), u(at + 8 + 48) + 1));
        }
        at += 8 + u(at + 4) + (u(at + 4) & 1);
    }
    None
}

/// Одна область карты: какой файл на каких клавишах и при какой силе звучит.
#[derive(Clone, Debug)]
pub struct Region {
    pub file: PathBuf,
    pub root: f32,
    pub lo: i32,
    pub hi: i32,
    pub vlo: i32,
    pub vhi: i32,
    pub seq: i32,
    pub ops: HashMap<String, String>,
}

fn key(s: &str) -> Option<i32> {
    if let Ok(n) = s.parse::<i32>() {
        return Some(n);
    }
    let l = s.to_lowercase();
    let mut c = l.chars();
    let base = [9, 11, 0, 2, 4, 5, 7][(c.next()? as usize).checked_sub('a' as usize).filter(|i| *i < 7)?];
    let rest: String = c.collect();
    let (add, rest) = if let Some(r) = rest.strip_prefix('#') {
        (1, r)
    } else if let Some(r) = rest.strip_prefix('b') {
        (-1, r)
    } else {
        (0, rest.as_str())
    };
    Some(base + add + 12 * (rest.parse::<i32>().ok()? + 1))
}

/// Читает карту SFZ. Понимает группы, `#define` и `#include`.
pub fn sfz(path: &Path) -> Res<Vec<Region>> {
    let mut defs: Vec<(String, String)> = vec![];
    let mut text = String::new();
    load(path, path.parent().ok_or("нет папки")?, &mut defs, &mut text, 0)?;
    let mut level: [HashMap<String, String>; 4] = Default::default();
    let mut control: HashMap<String, String> = HashMap::new();
    let mut now = 9;
    let mut out: Vec<HashMap<String, String>> = vec![];
    // Разрезаем на заголовки и пары «имя=значение»; в значении могут быть пробелы.
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("");
        let mut rest = line.trim();
        while !rest.is_empty() {
            if let Some(r) = rest.strip_prefix('<') {
                let Some((h, r)) = r.split_once('>') else { break };
                if now == 3 {
                    out.push(level[3].clone());
                }
                now = match h {
                    "control" => 8,
                    "global" => 0,
                    "master" => 1,
                    "group" => 2,
                    "region" => 3,
                    _ => 9,
                };
                if now < 4 {
                    for l in level.iter_mut().skip(now) {
                        l.clear();
                    }
                }
                rest = r.trim_start();
                continue;
            }
            let Some((name, r)) = rest.split_once('=') else { break };
            // Значение тянется до следующего «слово=» или до «<».
            let mut end = r.len();
            for (i, _) in r.match_indices(' ') {
                let w = r[i + 1..].trim_start();
                let word: String = w.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if w.starts_with('<') || (!word.is_empty() && w[word.len()..].starts_with('=')) {
                    end = i;
                    break;
                }
            }
            if let Some(i) = r[..end].find('<') {
                end = i;
            }
            let (k, v) = (name.trim().to_string(), r[..end].trim().to_string());
            match now {
                0..=3 => _ = level[now].insert(k, v),
                8 => _ = control.insert(k, v),
                _ => {}
            }
            // Области наследуют всё, что выше.
            if now == 3 {
                for l in 0..3 {
                    for (k, v) in level[l].clone() {
                        level[3].entry(k).or_insert(v);
                    }
                }
            }
            rest = r[end..].trim_start();
        }
    }
    if now == 3 {
        out.push(level[3].clone());
    }
    let dir = path.parent().ok_or("нет папки")?;
    let base = control.get("default_path").cloned().unwrap_or_default();
    let mut v = vec![];
    for o in out {
        let Some(s) = o.get("sample") else { continue };
        let num = |k: &str, d: i32| o.get(k).and_then(|x| key(x)).unwrap_or(d);
        let k = num("key", -1);
        let root = num("pitch_keycenter", if k >= 0 { k } else { 60 });
        v.push(Region {
            file: dir.join(format!("{base}{s}").replace('\\', "/")),
            root: root as f32,
            lo: num("lokey", if k >= 0 { k } else { 0 }),
            hi: num("hikey", if k >= 0 { k } else { 127 }),
            vlo: num("lovel", 0),
            vhi: num("hivel", 127),
            seq: num("seq_position", 1),
            ops: o.clone(),
        });
    }
    Ok(v)
}

fn load(path: &Path, root: &Path, defs: &mut Vec<(String, String)>, out: &mut String, depth: usize) -> Res<()> {
    if depth > 6 {
        return Err("слишком глубокие вложения".into());
    }
    let d = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    for line in String::from_utf8_lossy(&d).lines() {
        let l = line.trim();
        if let Some(r) = l.strip_prefix("#define") {
            let mut w = r.split_whitespace();
            if let (Some(a), Some(b)) = (w.next(), w.next()) {
                defs.push((a.into(), b.into()));
                defs.sort_by_key(|x| std::cmp::Reverse(x.0.len()));
            }
            continue;
        }
        if let Some(r) = l.strip_prefix("#include") {
            let f = root.join(r.trim().trim_matches('"').replace('\\', "/"));
            if f.exists() {
                load(&f, root, defs, out, depth + 1)?;
            }
            continue;
        }
        let mut s = l.to_string();
        if s.contains('$') {
            for (a, b) in defs.iter() {
                s = s.replace(a.as_str(), b);
            }
        }
        out.push_str(&s);
        out.push('\n');
    }
    Ok(())
}

/// Банк SF2/SF3: только то, что нужно, чтобы достать отдельные инструменты.
pub struct Sf {
    d: Vec<u8>,
    smpl: usize,
    tables: HashMap<[u8; 4], (usize, usize)>,
}

pub struct SfZone {
    pub root: f32,
    pub lo: i32,
    pub hi: i32,
    pub vlo: i32,
    pub vhi: i32,
    /// Затухание: сколько секунд звук держится, на сколько децибел в секунду падает и где останавливается.
    pub hold: f32,
    pub fall: f32,
    pub floor: f32,
    pub sample: usize,
}

impl Sf {
    pub fn open(path: &Path) -> Res<Self> {
        let d = std::fs::read(path).map_err(|e| e.to_string())?;
        if d.len() < 12 || &d[8..12] != b"sfbk" {
            return Err("не SoundFont".into());
        }
        let size = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        let (mut at, mut smpl, mut tables) = (12, 0, HashMap::new());
        while at + 12 <= d.len() {
            let end = (at + 8 + size(at + 4)).min(d.len());
            if &d[at..at + 4] == b"LIST" {
                let mut i = at + 12;
                while i + 8 <= end {
                    let id = [d[i], d[i + 1], d[i + 2], d[i + 3]];
                    if &id == b"smpl" {
                        smpl = i + 8;
                    }
                    tables.insert(id, (i + 8, size(i + 4)));
                    i += 8 + size(i + 4) + (size(i + 4) & 1);
                }
            }
            at = end + (end & 1);
        }
        Ok(Self { d, smpl, tables })
    }
    fn table(&self, id: &[u8; 4], row: usize) -> Vec<&[u8]> {
        let (a, n) = self.tables.get(id).copied().unwrap_or((0, 0));
        self.d[a..a + n].chunks_exact(row).collect()
    }
    fn u16(b: &[u8], i: usize) -> usize {
        u16::from_le_bytes([b[i], b[i + 1]]) as usize
    }
    fn text(b: &[u8]) -> String {
        String::from_utf8_lossy(b).trim_end_matches('\0').trim().to_string()
    }
    pub fn presets(&self) -> Vec<(usize, usize, String)> {
        let h = self.table(b"phdr", 38);
        h[..h.len().saturating_sub(1)].iter().map(|b| (Self::u16(b, 22), Self::u16(b, 20), Self::text(&b[..20]))).collect()
    }
    fn gens(&self, bag: &[u8; 4], gen_: &[u8; 4], from: usize, to: usize) -> Vec<HashMap<usize, u16>> {
        let (bags, gens) = (self.table(bag, 4), self.table(gen_, 4));
        (from..to)
            .map(|z| (Self::u16(bags[z], 0)..Self::u16(bags[z + 1], 0)).map(|g| (Self::u16(gens[g], 0), Self::u16(gens[g], 2) as u16)).collect())
            .collect()
    }
    pub fn zones(&self, bank: usize, preset: usize) -> Vec<SfZone> {
        let (ph, inst, sh) = (self.table(b"phdr", 38), self.table(b"inst", 22), self.table(b"shdr", 46));
        let mut out = vec![];
        for w in ph.windows(2).filter(|w| Self::u16(w[0], 22) == bank && Self::u16(w[0], 20) == preset) {
            for pz in self.gens(b"pbag", b"pgen", Self::u16(w[0], 24), Self::u16(w[1], 24)) {
                let Some(&i) = pz.get(&41) else { continue };
                let (a, b) = (Self::u16(inst[i as usize], 20), Self::u16(inst[i as usize + 1], 20));
                let mut global: HashMap<usize, u16> = HashMap::new();
                for z in self.gens(b"ibag", b"igen", a, b) {
                    let Some(&s) = z.get(&53) else {
                        global = z;
                        continue;
                    };
                    let get = |k: usize| z.get(&k).or(global.get(&k)).copied();
                    let range = |k: usize| get(k).map_or((0, 127), |v| ((v & 255) as i32, (v >> 8) as i32));
                    let prange = |k: usize| pz.get(&k).map_or((0, 127), |v| ((v & 255) as i32, (v >> 8) as i32));
                    let h = sh[s as usize];
                    let cents_of = |k: usize| get(k).map_or(-12000.0, |v| v as i16 as f32) + pz.get(&k).map_or(0.0, |v| *v as i16 as f32);
                    let root = get(58).filter(|v| *v < 128).map_or(h[40] as f32, |v| v as f32);
                    let cents = h[41] as i8 as f32 + get(52).unwrap_or(0) as i16 as f32 + 100.0 * get(51).unwrap_or(0) as i16 as f32;
                    let (k, v, pk, pv) = (range(43), range(44), prange(43), prange(44));
                    out.push(SfZone {
                        root: root - cents / 100.0,
                        lo: k.0.max(pk.0),
                        hi: k.1.min(pk.1),
                        vlo: v.0.max(pv.0),
                        vhi: v.1.min(pv.1),
                        hold: 2f32.powf(cents_of(35) / 1200.0),
                        fall: 100.0 / 2f32.powf(cents_of(36) / 1200.0),
                        floor: (get(37).unwrap_or(0) as i16 as f32 + pz.get(&37).map_or(0.0, |v| *v as i16 as f32)) / 10.0,
                        sample: s as usize,
                    });
                }
            }
        }
        out.retain(|z| z.lo <= z.hi && z.vlo <= z.vhi);
        out
    }
    /// Звук одной записи и её петля.
    pub fn sample(&self, i: usize) -> Res<(Pcm, usize, usize)> {
        let sh = self.table(b"shdr", 46);
        let h = sh.get(i).ok_or("нет записи")?;
        let n = |k: usize| u32::from_le_bytes([h[k], h[k + 1], h[k + 2], h[k + 3]]) as usize;
        let (a, b) = (self.smpl + n(20), self.smpl + n(24));
        let d = self.d.get(a..b).ok_or("запись за пределами файла")?;
        let mut r = lewton::inside_ogg::OggStreamReader::new(Cursor::new(d)).map_err(|e| e.to_string())?;
        let mut v = vec![];
        while let Some(p) = r.read_dec_packet_generic::<Vec<Vec<f32>>>().map_err(|e| e.to_string())? {
            v.extend_from_slice(&p[0]);
        }
        Ok((Pcm { sr: n(36) as f32, ch: vec![v] }, n(28), n(32)))
    }
}

/// Распаковывает архив в новую пустую папку. Имена с выходом наружу не пропускаются.
pub fn unpack(file: &Path, dir: &Path) -> Res<usize> {
    let safe = |name: &str| -> Res<PathBuf> {
        let p = Path::new(name);
        if p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) { Ok(dir.join(p)) } else { Err(format!("опасное имя: {name}")) }
    };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut count = 0;
    let mut put = |name: &str, r: &mut dyn Read| -> Res<()> {
        let to = safe(name)?;
        std::fs::create_dir_all(to.parent().ok_or("нет папки")?).map_err(|e| e.to_string())?;
        let mut f = std::fs::File::create(&to).map_err(|e| e.to_string())?;
        std::io::copy(r, &mut f).map_err(|e| e.to_string())?;
        count += 1;
        Ok(())
    };
    if file.extension().is_some_and(|e| e == "7z") {
        let mut a = sevenz_rust2::ArchiveReader::open(file, sevenz_rust2::Password::empty()).map_err(|e| e.to_string())?;
        let mut bad = None;
        a.for_each_entries(|e, r| {
            if !e.is_directory() {
                if let Err(x) = put(e.name(), r) {
                    bad = Some(x);
                    return Ok(false);
                }
            }
            Ok(true)
        })
        .map_err(|e| e.to_string())?;
        if let Some(x) = bad {
            return Err(x);
        }
    } else {
        // tar.xz: снимаем xz, затем идём по записям tar.
        let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
        let mut d = vec![];
        lzma_rust2::XzReader::new(std::io::BufReader::new(f), true).read_to_end(&mut d).map_err(|e| e.to_string())?;
        let mut at = 0;
        while at + 512 <= d.len() && d[at] != 0 {
            let h = &d[at..at + 512];
            let text = |a: usize, b: usize| String::from_utf8_lossy(&h[a..b]).trim_end_matches('\0').trim().to_string();
            let size = usize::from_str_radix(text(124, 136).trim_end_matches([' ', '\0']), 8).map_err(|e| e.to_string())?;
            let (pre, name) = (text(345, 500), text(0, 100));
            let full = if pre.is_empty() || &h[257..262] != b"ustar" { name } else { format!("{pre}/{name}") };
            if matches!(h[156], b'0' | 0) {
                put(&full, &mut &d[at + 512..at + 512 + size])?;
            }
            at += 512 + size.next_multiple_of(512);
        }
    }
    Ok(count)
}
