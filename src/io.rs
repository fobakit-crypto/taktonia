//! Файлы: WAV, MIDI, проекты и папка программы.
use crate::lang::tr;
use crate::params::DRUMS;
use crate::t;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::dsp::Rng;
use crate::model::*;
use crate::tempo::Clock;
use crate::voice::Sample;

/// Папка программы: «Музыка/Taktonia».
pub fn home() -> PathBuf {
    // Самопроверка получает свою папку и не трогает файлы пользователя.
    if let Some(d) = std::env::var_os("TAKTONIA_HOME") {
        return d.into();
    }
    if crate::quiet() {
        return std::env::temp_dir().join("taktonia-test");
    }
    let base = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    base.join("Music").join("Taktonia")
}

/// Сначала пишет во временный файл: при сбое старая версия не пропадёт.
pub fn write_safe(path: &Path, data: &[u8]) -> Result<(), String> {
    let err = |e: std::io::Error| t!("Could not write {}: {}", path.display(), e);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(err)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut f = std::fs::File::create(&tmp).map_err(err)?;
    f.write_all(data).map_err(err)?;
    f.sync_all().map_err(err)?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(err)
}

pub fn save_project(p: &Project, path: &Path) -> Result<(), String> {
    let data = serde_json::to_vec_pretty(p).map_err(|e| e.to_string())?;
    write_safe(path, &data)
}

pub fn load_project(path: &Path) -> Result<Project, String> {
    let data = std::fs::read(path).map_err(|e| t!("Could not open the file: {}", e))?;
    let mut p: Project = serde_json::from_slice(&data).map_err(|_| tr("This is not a Taktonia project, or the file is damaged").to_string())?;
    p.sanitize();
    Ok(p)
}

/// Прежняя версия проекта. Время, в секундах от 1970 года, записано в имени файла.
#[derive(Clone)]
pub struct Version {
    pub path: PathBuf,
    pub name: String,
    pub at: u64,
}

/// Сколько версий хранить: одного трека и всего.
const PER_NAME: usize = 15;
const IN_ALL: usize = 60;

pub fn versions_dir() -> PathBuf {
    home().join("earlier versions")
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Когда файл сохранили.
pub fn saved_at(path: &Path) -> Option<u64> {
    let t = std::fs::metadata(path).ok()?.modified().ok()?;
    t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// Все версии, новые первыми. Чужие файлы в этой папке не считаются.
pub fn versions(dir: &Path) -> Vec<Version> {
    let mut v: Vec<Version> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.extension()? != "takt" {
                return None;
            }
            let (name, at) = path.file_stem()?.to_str()?.rsplit_once(' ')?;
            let (name, at) = (name.to_string(), at.parse().ok()?);
            Some(Version { path, name, at })
        })
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.at));
    v
}

/// Откладывает версию проекта. Если с прошлой прошло меньше `gap` секунд или ничего не изменилось, не пишет.
pub fn keep_version(dir: &Path, p: &Project, at: u64, gap: u64) -> Result<bool, String> {
    let name: String = tr(&p.name).chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).take(40).collect();
    let name = if name.trim().is_empty() { "Taktonia" } else { name.trim() };
    let data = serde_json::to_vec_pretty(p).map_err(|e| e.to_string())?;
    let mut at = at;
    if let Some(last) = versions(dir).iter().find(|x| x.name == name) {
        if last.at + gap > at || std::fs::read(&last.path).is_ok_and(|d| d == data) {
            return Ok(false);
        }
        at = at.max(last.at + 1);
    }
    write_safe(&dir.join(format!("{name} {at}.takt")), &data)?;
    let mut same = 0;
    for (i, x) in versions(dir).into_iter().enumerate() {
        same += (x.name == name) as usize;
        if i >= IN_ALL || x.name == name && same > PER_NAME {
            let _ = std::fs::remove_file(x.path);
        }
    }
    Ok(true)
}

/// Стерео WAV, 16 бит. `data` чередует левый и правый каналы.
pub fn wav_bytes(data: &[f32], sr: u32) -> Vec<u8> {
    let bytes = data.len() as u32 * 2;
    let mut o = Vec::with_capacity(44 + bytes as usize);
    o.extend_from_slice(b"RIFF");
    o.extend_from_slice(&(36 + bytes).to_le_bytes());
    o.extend_from_slice(b"WAVEfmt ");
    o.extend_from_slice(&16u32.to_le_bytes());
    o.extend_from_slice(&1u16.to_le_bytes());
    o.extend_from_slice(&2u16.to_le_bytes());
    o.extend_from_slice(&sr.to_le_bytes());
    o.extend_from_slice(&(sr * 4).to_le_bytes());
    o.extend_from_slice(&4u16.to_le_bytes());
    o.extend_from_slice(&16u16.to_le_bytes());
    o.extend_from_slice(b"data");
    o.extend_from_slice(&bytes.to_le_bytes());
    let mut rng = Rng(77);
    for v in data {
        // Дизеринг: тихие хвосты затухают гладко, без хруста.
        let d = if *v == 0.0 { 0.0 } else { rng.unit() - rng.unit() };
        let s = (v * 32767.0 + d).round().clamp(-32768.0, 32767.0) as i16;
        o.extend_from_slice(&s.to_le_bytes());
    }
    o
}

/// Звуковые файлы, которые можно взять в трек.
pub const SOUNDS: [&str; 6] = ["wav", "mp3", "m4a", "aac", "flac", "wma"];

/// Читает WAV сама, остальное отдаёт кодекам Windows.
pub fn read_sound(path: &Path) -> Result<Sample, String> {
    let d = std::fs::read(path).map_err(|e| t!("Could not open {}: {}", path.display(), e))?;
    let own = d.starts_with(b"RIFF");
    parse_wav(&d).or_else(|e| {
        drop(d);
        crate::media::read(path).map_err(|m| if own { e } else { m })
    })
}

pub fn parse_wav(d: &[u8]) -> Result<Sample, String> {
    let bad = || tr("This WAV file is damaged").to_string();
    if d.len() < 12 || &d[0..4] != b"RIFF" || &d[8..12] != b"WAVE" {
        return Err(bad());
    }
    let u16a = |i: usize| d.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32a = |i: usize| d.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (mut fmt, mut at) = (None, 12);
    while let Some(size) = u32a(at + 4) {
        let body = at + 8;
        let end = body.saturating_add(size as usize).min(d.len());
        match &d[at..at + 4] {
            b"fmt " => {
                let mut tag = u16a(body).ok_or_else(bad)?;
                if tag == 0xFFFE {
                    tag = u16a(body + 24).ok_or_else(bad)?;
                }
                fmt = Some((
                    tag,
                    u16a(body + 2).ok_or_else(bad)? as usize,
                    u32a(body + 4).ok_or_else(bad)?,
                    u16a(body + 14).ok_or_else(bad)? as usize,
                ));
            }
            b"data" => {
                let (tag, ch, sr, bits) = fmt.ok_or_else(bad)?;
                let w = bits / 8;
                if ch == 0 || w == 0 || !(4000..=400_000).contains(&sr) {
                    return Err(bad());
                }
                let conv = |b: &[u8]| -> f32 {
                    match (tag, bits) {
                        (1, 8) => (b[0] as f32 - 128.0) / 128.0,
                        (1, 16) => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
                        (1, 24) => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
                        (1, 32) => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
                        (3, 32) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                        _ => f32::NAN,
                    }
                };
                if !matches!((tag, bits), (1, 8 | 16 | 24 | 32) | (3, 32)) {
                    return Err(tr("This kind of WAV is not supported. Save it as 16-bit WAV").into());
                }
                let (mut l, mut r) = (vec![], vec![]);
                for f in d[body.min(end)..end].chunks_exact(w * ch) {
                    let a = conv(&f[..w]);
                    let b = if ch > 1 { conv(&f[w..w * 2]) } else { a };
                    l.push(if a.is_finite() { a } else { 0.0 });
                    r.push(if b.is_finite() { b } else { 0.0 });
                }
                if l.len() < 8 {
                    return Err(tr("The file is empty").into());
                }
                return Ok(Sample::new(sr as f32, l, r));
            }
            _ => {}
        }
        at = body + size as usize + (size as usize & 1);
        if at >= d.len() {
            break;
        }
    }
    Err(bad())
}

fn var_len(o: &mut Vec<u8>, v: u32) {
    for s in (1..5).rev() {
        if v >> (7 * s) != 0 {
            o.push((v >> (7 * s)) as u8 & 0x7F | 0x80);
        }
    }
    o.push(v as u8 & 0x7F);
}

/// Все ноты трека по порядку, как они звучат в песне. Без песни берётся первая часть.
fn flat(p: &Project, track: u32) -> Vec<Note> {
    let mut v = vec![];
    let bar = p.bar();
    if p.song_bars() == 0 {
        if let Some(n) = p.parts.first().and_then(|x| x.notes.get(&track)) {
            v.extend_from_slice(n);
        }
    }
    for part in &p.parts {
        let Some(notes) = part.notes.get(&track) else { continue };
        let notes: Vec<Note> = notes.iter().filter(|n| !n.mute).copied().collect();
        for c in &part.clips {
            for rep in (0..c.len + c.off).step_by(part.bars.max(1) as usize) {
                for n in &notes {
                    let Some(t) = (rep * bar + n.t).checked_sub(c.off * bar) else { continue };
                    if n.t < part.ticks(bar) && t < c.len * bar {
                        v.push(Note { t: c.bar * bar + t, len: n.len.min(c.len * bar - t), ..*n });
                    }
                }
            }
        }
    }
    v.sort_by_key(|n| n.t);
    v
}

pub fn midi_bytes(p: &Project) -> Vec<u8> {
    let p = &crate::chords::resolve(p.clone());
    let mut o = vec![];
    o.extend_from_slice(b"MThd\0\0\0\x06\0\x01");
    o.extend_from_slice(&(p.tracks.len() as u16 + 1).to_be_bytes());
    o.extend_from_slice(&(PPQ as u16).to_be_bytes());
    let mut push = |body: Vec<u8>| {
        o.extend_from_slice(b"MTrk");
        o.extend_from_slice(&(body.len() as u32 + 4).to_be_bytes());
        o.extend_from_slice(&body);
        o.extend_from_slice(&[0, 0xFF, 0x2F, 0]);
    };
    let m = p.meter();
    let mut b = vec![0, 0xFF, 0x58, 4, m.count as u8, if m.unit == PPQ { 2 } else { 3 }, (24 * m.beat() / PPQ) as u8, 8];
    // Плавный темп записывается ступеньками по восьмой. Длина ступеньки средняя, поэтому время не уплывает.
    let clock = Clock::new(p);
    let end = if clock.moves() { p.song_bars().max(1) * p.bar() } else { 1 };
    let (mut last, mut said) = (0, 0);
    for t in (0..end).step_by(PPQ as usize / 2) {
        let len = (PPQ / 2) as f64;
        let us = if clock.moves() { ((clock.sec(t as f64 + len) - clock.sec(t as f64)) * PPQ as f64 / len * 1e6).round() as u32 } else { (60_000_000.0 / p.bpm) as u32 };
        if us != said {
            var_len(&mut b, t - last);
            b.extend_from_slice(&[0xFF, 0x51, 3, (us >> 16) as u8, (us >> 8) as u8, us as u8]);
            (last, said) = (t, us);
        }
    }
    push(b);
    // Стандартные номера для наших барабанов.
    const GM: [u8; DRUMS.len()] = [36, 38, 39, 42, 46, 47, 63, 37, 70, 56, 49, 51, 54, 61, 75, 81, 76, 73, 41, 64];
    let mut chan = 0;
    for t in &p.tracks {
        let drum = t.inst.kind == crate::params::InstKind::Drum;
        let ch = if drum { 9 } else { chan };
        if !drum {
            chan = if chan == 8 { 10 } else { (chan + 1) % 16 };
        }
        let mut ev: Vec<(u32, u8, [u8; 3])> = vec![];
        for n in flat(p, t.id) {
            let k = if drum { GM[(t.inst.p[0].round() as usize).min(GM.len() - 1)] } else { n.key };
            ev.push((n.t, 1, [0x90 | ch, k, (n.vel * 127.0).clamp(1.0, 127.0) as u8]));
            ev.push((n.t + n.len, 0, [0x80 | ch, k, 0]));
        }
        ev.sort_by_key(|e| (e.0, e.1));
        let mut b = vec![0, 0xFF, 3];
        var_len(&mut b, t.name.len() as u32);
        b.extend_from_slice(t.name.as_bytes());
        if let Some(n) = crate::catalog::to_midi(&t.inst).filter(|_| !drum) {
            b.extend_from_slice(&[0, 0xC0 | ch, n]);
        }
        let mut last = 0;
        for (at, _, m) in ev {
            var_len(&mut b, at - last);
            b.extend_from_slice(&m);
            last = at;
        }
        push(b);
    }
    o
}

pub struct MidiTrack {
    pub name: String,
    pub drum: bool,
    /// Номер инструмента, если он указан в файле.
    pub program: Option<u8>,
    pub notes: Vec<Note>,
}

pub struct MidiFile {
    /// Где и какой темп начинается, по порядку.
    pub tempo: Vec<(u32, f32)>,
    /// Номер размера в `METERS`.
    pub meter: u8,
    pub tracks: Vec<MidiTrack>,
}

/// Читает MIDI-файл: темп, размер и дорожки с нотами.
pub fn parse_midi(d: &[u8]) -> Result<MidiFile, String> {
    let bad = || tr("Could not read the MIDI file").to_string();
    if d.len() < 14 || &d[..4] != b"MThd" {
        return Err(bad());
    }
    let div = u16::from_be_bytes([d[12], d[13]]) as u64;
    if div == 0 || div & 0x8000 != 0 {
        return Err(bad());
    }
    let tick = |t: u64| (t * PPQ as u64 / div).min(u32::MAX as u64 / 2) as u32;
    let mut at = 14;
    let (mut tempo, mut meter, mut out) = (vec![], None, vec![]);
    let mut program = [None; 16];
    while at + 8 <= d.len() {
        let size = u32::from_be_bytes([d[at + 4], d[at + 5], d[at + 6], d[at + 7]]) as usize;
        let end = (at + 8).saturating_add(size).min(d.len());
        let b = &d[at + 8..end];
        let is_track = &d[at..at + 4] == b"MTrk";
        at = end;
        if !is_track {
            continue;
        }
        let mut i = 0;
        let (mut t, mut run) = (0u64, 0u8);
        let mut name = String::new();
        let mut open: Vec<(u8, u8, u32, f32)> = vec![];
        let mut by_ch: std::collections::BTreeMap<u8, Vec<Note>> = Default::default();
        let var = |i: &mut usize| -> Option<u64> {
            let mut v = 0u64;
            for _ in 0..4 {
                let x = *b.get(*i)?;
                *i += 1;
                v = v << 7 | (x & 0x7F) as u64;
                if x & 0x80 == 0 {
                    return Some(v);
                }
            }
            None
        };
        while i < b.len() {
            let Some(dt) = var(&mut i) else { break };
            t += dt;
            let Some(&s) = b.get(i) else { break };
            let st = if s & 0x80 != 0 {
                i += 1;
                s
            } else {
                run
            };
            match st {
                0xFF => {
                    let Some(&kind) = b.get(i) else { break };
                    i += 1;
                    let Some(n) = var(&mut i) else { break };
                    let Some(data) = b.get(i..i.saturating_add(n as usize)) else { break };
                    i += n as usize;
                    if kind == 0x51 && data.len() == 3 {
                        let us = u32::from_be_bytes([0, data[0], data[1], data[2]]).max(1);
                        tempo.push((tick(t), (60_000_000.0 / us as f32).clamp(20.0, 360.0)));
                    } else if kind == 0x58 && data.len() >= 2 && meter.is_none() {
                        meter = Some(match (data[0], data[1]) {
                            (3, 1 | 2) => 1,
                            (3 | 6 | 9 | 12, 3 | 4) => 2,
                            _ => 0,
                        });
                    } else if kind == 3 {
                        name = String::from_utf8_lossy(data).chars().take(40).collect();
                    }
                }
                0xF0 | 0xF7 => {
                    let Some(n) = var(&mut i) else { break };
                    i = i.saturating_add(n as usize);
                }
                0x80..=0xEF => {
                    run = st;
                    let n = if matches!(st >> 4, 0xC | 0xD) { 1 } else { 2 };
                    let Some(m) = b.get(i..i + n) else { break };
                    i += n;
                    let ch = st & 15;
                    let on = st >> 4 == 9 && m[1] > 0;
                    if st >> 4 == 0xC && by_ch.get(&ch).is_none_or(|v| v.is_empty()) {
                        program[ch as usize] = Some(m[0] & 0x7F);
                    }
                    if st >> 4 == 8 || st >> 4 == 9 {
                        let key = m[0] & 0x7F;
                        if let Some(k) = open.iter().position(|o| o.0 == ch && o.1 == key) {
                            let o = open.remove(k);
                            by_ch.entry(ch).or_default().push(Note { t: o.2, len: (tick(t).saturating_sub(o.2)).max(1), key, vel: o.3, ..Note::default() });
                        }
                        if on {
                            open.push((ch, key, tick(t), (m[1] as f32 / 127.0).max(0.05)));
                        }
                    }
                }
                _ => break,
            }
        }
        for (ch, notes) in by_ch {
            out.push(MidiTrack { name: name.clone(), drum: ch == 9, program: program[ch as usize], notes });
        }
    }
    // Живая запись меняет темп сотни раз. Разница меньше удара в минуту не слышна, её пропускаем.
    tempo.sort_by_key(|x| x.0);
    let mut steps: Vec<(u32, f32)> = vec![];
    for x in tempo {
        match steps.last_mut() {
            Some(l) if l.0 == x.0 => l.1 = x.1,
            Some(l) if (l.1 - x.1).abs() < 0.75 => {}
            _ => steps.push(x),
        }
    }
    steps.truncate(2000);
    Ok(MidiFile { tempo: steps, meter: meter.unwrap_or(0), tracks: out })
}

/// Запись BMP: нужна только для снимков окна при самопроверке.
pub fn bmp_bytes(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    let row = (w * 3).div_ceil(4) * 4;
    let mut o = vec![];
    o.extend_from_slice(b"BM");
    o.extend_from_slice(&((54 + row * h) as u32).to_le_bytes());
    o.extend_from_slice(&[0; 4]);
    o.extend_from_slice(&54u32.to_le_bytes());
    o.extend_from_slice(&40u32.to_le_bytes());
    o.extend_from_slice(&(w as i32).to_le_bytes());
    o.extend_from_slice(&(h as i32).to_le_bytes());
    o.extend_from_slice(&[1, 0, 24, 0]);
    o.extend_from_slice(&[0; 24]);
    for y in (0..h).rev() {
        let s = o.len();
        for x in 0..w {
            let i = (y * w + x) * 4;
            o.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i]]);
        }
        o.resize(s + row, 0);
    }
    o
}
