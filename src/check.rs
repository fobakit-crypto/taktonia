//! Самопроверка звука: `taktonia --check` и `taktonia --render файл.wav [номер стиля]`.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32};

use crate::engine::*;
use crate::model::*;
use crate::params::*;
use crate::voice::Sample;
use crate::tempo::{self, Clock};
use crate::{catalog, edit, io, library, media, styles};

pub const SR: f32 = 48000.0;

fn snap(p: Project, bank: Bank) -> Snapshot {
    Snapshot::whole(p, Arc::new(bank))
}

fn play(p: Project, bank: Bank) -> Vec<f32> {
    render(snap(p, bank), SR, &AtomicU32::new(0), &AtomicBool::new(false)).unwrap_or_default()
}

fn one(inst: Instrument, key: u8, len: u32) -> Project {
    let mut p = Project { bpm: 120.0, master_vol: 0.894_427_2, ..Default::default() };
    let i = p.add_track("t", inst);
    p.tracks[i].vol = 0.894_427_2;
    let id = p.tracks[i].id;
    let x = p.add_part("p", 1);
    p.parts[x].notes = BTreeMap::from([(id, vec![Note { t: 0, len, key, vel: 0.8, ..Note::default() }])]);
    p
}

fn stats(v: &[f32]) -> (f32, f32, bool) {
    let pk = v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let rms = (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt();
    (pk, rms, v.iter().all(|x| x.is_finite()))
}

/// Высота тона через автокорреляцию.
/// Отсчёт перед записью: щелчки стоят ровно, музыка начинается точно в срок.
fn count_tests() -> Vec<(bool, String)> {
    use crate::engine::*;
    use crate::model::*;
    use crate::params::InstKind;
    const SR: f32 = 48000.0;
    let mut p = Project { bpm: 120.0, master_vol: 0.6, ..Default::default() };
    p.ready();
    let x = p.add_part("p", 1);
    p.parts[x].clips.push(Clip { bar: 0, len: 1, off: 0 });
    let i = p.add_track("t", Instrument::new(InstKind::Drum));
    let id = p.tracks[i].id;
    p.parts[x].notes.insert(id, vec![Note { t: 0, len: STEP, key: 60, vel: 1.0, ..Note::default() }]);
    let sh = std::sync::Arc::new(Shared::new());
    let (tx, rx) = std::sync::mpsc::channel();
    let snap = Snapshot::new(p, std::sync::Arc::new(Bank::new()), std::sync::Arc::default());
    let mut live = Live { engine: Engine::new(SR, snap), shared: sh.clone(), rx };
    let mut run = |n: usize, at: &mut i64| {
        let mut v = vec![0.0f32; n * 2];
        for c in v.chunks_mut(960) {
            live.fill(c, *at);
            *at += (c.len() as f64 / 2.0 / SR as f64 * 1e9) as i64;
        }
        v
    };
    let mut at = 1_000_000_000i64;
    let t0 = at;
    let _ = tx.send(Cmd::Count(Mode::Song, 0.0, 4));
    let v = run(24_000 * 5, &mut at);
    // Начала звуков: первый громкий отсчёт после тишины.
    let mut on = vec![];
    let mut calm = 9999;
    for (k, f) in v.chunks_exact(2).enumerate() {
        if f[0].abs() > 0.02 {
            if calm > 6000 {
                on.push(k as i64);
            }
            calm = 0;
        } else {
            calm += 1;
        }
    }
    let gaps: Vec<i64> = on.windows(2).map(|w| w[1] - w[0]).collect();
    let even = on.len() == 5 && gaps[..3].iter().all(|g| (g - 24_000).abs() <= 1) && (gaps[3] - 24_000).abs() < 60;
    let start = sh.start_ns.load(std::sync::atomic::Ordering::Relaxed) as i64;
    let told = (start - t0) as f64 / 1e9 * SR as f64;
    let heard = on.last().map_or(0.0, |x| *x as f64);
    let mut out = vec![(even && sh.playing.load(std::sync::atomic::Ordering::Relaxed), format!("отсчёт: четыре щелчка и музыка, промежутки {gaps:?} при 24000"))];
    out.push(((heard - told).abs() < 60.0, format!("отсчёт: время старта названо с точностью {:.1} мс", (heard - told).abs() / 48.0)));
    let _ = tx.send(Cmd::Count(Mode::Song, 0.0, 4));
    run(30_000, &mut at);
    let _ = tx.send(Cmd::Stop);
    let v = run(96_000, &mut at);
    let tail = v[40_000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let left = f32::from_bits(sh.count.load(std::sync::atomic::Ordering::Relaxed));
    out.push((tail < 1e-3 && left == 0.0, format!("отсчёт: «Стоп» его отменяет, потом тишина {tail:.5}")));
    out
}

fn pitch(v: &[f32], lo: f32, hi: f32) -> f32 {
    pitch_at(v, lo, hi, 0.93)
}

/// Сила одной частоты в звуке.
fn power(m: &[f32], hz: f32) -> f32 {
    let n = m.len() as f32;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, x) in m.iter().enumerate() {
        let w = 0.5 - 0.5 * (i as f32 / n * std::f32::consts::TAU).cos();
        let (s, c) = (i as f64 * hz as f64 / SR as f64 * std::f64::consts::TAU).sin_cos();
        re += (x * w) as f64 * c;
        im += (x * w) as f64 * s;
    }
    ((re * re + im * im).sqrt() * 4.0 / n as f64) as f32
}

/// Нечётные обертоны ноты `want` относительно чётных. У ноты октавой выше их нет совсем.
fn odd(v: &[f32], want: f32) -> f32 {
    let m: Vec<f32> = v.chunks(2).take(SR as usize / 2).map(|f| f[0] + f[1]).collect();
    let top = |k: f32| (-6..=6).map(|c| power(&m, want * k * 2f32.powf(c as f32 * 5.0 / 1200.0))).fold(0.0, f32::max);
    (top(1.0) + top(3.0) + top(5.0)) / (top(2.0) + top(4.0) + top(6.0)).max(1e-9)
}

/// Отклонение основного тона от `want` в центах по спектру. None, если самого тона почти не слышно.
pub fn cents_at(v: &[f32], want: f32) -> Option<f32> {
    let m: Vec<f32> = v.chunks(2).take(SR as usize).map(|f| f[0] + f[1]).collect();
    let n = m.len() as f32;
    let power = |hz: f32| power(&m, hz);
    let best = (-20..=20).map(|c| c as f32 * 5.0).map(|c| (c, power(want * 2f32.powf(c / 1200.0)))).max_by(|a, b| a.1.total_cmp(&b.1))?;
    let rms = (m.iter().map(|x| x * x).sum::<f32>() / n).sqrt();
    (best.1 > rms * 0.35 && best.0.abs() < 95.0).then_some(best.0)
}

fn pitch_at(v: &[f32], lo: f32, hi: f32, near: f32) -> f32 {
    let m: Vec<f32> = v.chunks(2).map(|f| f[0] + f[1]).collect();
    let n = 6000.min(m.len() / 2);
    let nsdf = |lag: usize| {
        let (mut a, mut e) = (0.0f32, 1e-9f32);
        for i in 0..n {
            a += m[i] * m[i + lag];
            e += m[i] * m[i] + m[i + lag] * m[i + lag];
        }
        2.0 * a / e
    };
    let (a, b) = ((SR / hi) as usize, (SR / lo) as usize);
    let c: Vec<f32> = (a - 1..=b + 1).map(nsdf).collect();
    let top = c.iter().cloned().fold(0.0, f32::max);
    for i in 1..c.len() - 1 {
        if c[i] > top * near && c[i] >= c[i - 1] && c[i] >= c[i + 1] {
            let off = 0.5 * (c[i - 1] - c[i + 1]) / (c[i - 1] - 2.0 * c[i] + c[i + 1] - 1e-9);
            return SR / (a as f32 - 1.0 + i as f32 + off);
        }
    }
    0.0
}

fn sine(hz: f32, secs: f32) -> Sample {
    let l: Vec<f32> = (0..(SR * secs) as usize).map(|i| (i as f32 * hz / SR * std::f32::consts::TAU).sin() * 0.5).collect();
    Sample::new(SR, l.clone(), l)
}

/// Проверяет живые инструменты: все на месте, в строе, не тише и не громче остальных, держат длинные ноты.
fn real_tests() -> Vec<(bool, String)> {
    let mut out = vec![];
    if !library::found() {
        return vec![(false, "Банк с живыми инструментами не найден".into())];
    }
    let lost: Vec<&str> = catalog::sounds().map(|s| s.id).filter(|id| !library::has(id)).collect();
    out.push((lost.is_empty(), format!("Все звуки каталога есть в банке {lost:?}")));
    let used: std::collections::BTreeSet<&str> = catalog::sounds().map(|s| s.id).collect();
    let spare: Vec<String> = library::sets().into_iter().map(|s| s.0).filter(|s| !used.contains(s.as_str()) && !s.contains('.')).collect();
    out.push((spare.is_empty(), format!("Лишних наборов в банке нет {spare:?}")));
    let lost: Vec<String> = (0..DRUMS.len() * 2).filter(|i| styles::hit((i / 2) as f32, (i % 2) as f32).patch().is_none()).map(|i| DRUMS[i / 2].to_string()).collect();
    out.push((lost.is_empty(), format!("Все барабаны записаны {lost:?}")));

    // У колоколов и литавр обертоны не кратны основному тону, автокорреляция их не понимает.
    // Удар оркестра сыгран сразу в нескольких октавах, одной высоты у него нет.
    const WILD: [&str; 7] = ["orchhit", "tubular", "timpani", "glockenspiel", "xylophone", "steeldrums", "celesta"];
    const HELD: [&str; 30] = [
        "fx.siren", "fx.vinyl", "fx.applause",
        "pipe", "drawbar", "rockorgan", "accordion", "harmonica", "trumpet", "mutedtrumpet", "horn", "trombone", "tuba", "brass", "altosax", "tenorsax",
        "barisax", "flute", "clarinet", "oboe", "bassoon", "piccolo", "recorder", "panflute", "strings", "violin", "cellos", "tremolo", "choir", "oohs",
    ];
    let mut list: Vec<&catalog::Sound> = vec![];
    for s in catalog::sounds() {
        if !list.iter().any(|x| x.id == s.id) {
            list.push(s);
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let got = std::sync::Mutex::new(vec![]);
    std::thread::scope(|sc| {
        for _ in 0..6 {
            sc.spawn(|| {
                while let Some(s) = list.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let mut lines = vec![];
                    let (mut worst, mut loud, mut each) = (0.0f32, vec![], String::new());
                    for d in [-7i32, 0, 5, 12] {
                        let key = (s.home as i32 + d) as u8;
                        let v = play(one(s.make(), key, PPQ * 3), Bank::new());
                        let (pk, _, fin) = stats(&v);
                        let e: f32 = v[..SR as usize * 2].iter().map(|x| x * x).sum::<f32>() / SR / 2.0;
                        loud.push(10.0 * e.max(1e-9).log10());
                        if !fin || !(0.02..0.97).contains(&pk) {
                            lines.push((false, format!("{}, нота {}: пик {pk:.2}", s.name, key_name(key))));
                        }
                        if !WILD.contains(&s.id) && !s.id.starts_with("fx.") {
                            let want = crate::dsp::key_hz(key as f32);
                            let hz = pitch(&v[SR as usize / 3..], want * 0.45, want * 2.3);
                            let mut c = 1200.0 * (hz.max(1.0) / want).log2();
                            each += &format!(" {}{c:+.0}", key_name(key));
                            // У органа с регистром 16′ нижняя октава звучит вместе с нотой, так и задумано.
                            if matches!(s.id, "drawbar" | "rockorgan") && c < -1100.0 {
                                c += 1200.0;
                            }
                            if (1150.0..1250.0).contains(&c) {
                                let k = odd(&v[SR as usize / 3..], want);
                                each += &format!("(нечётных {:.0}%)", k * 100.0);
                                // Клавинет звучит регистром на октаву выше, как у оригинала.
                                if k > 0.12 || s.id == "clav" {
                                    c -= 1200.0;
                                }
                            }
                            if c.abs() > 25.0 {
                                // У некоторых нот громче всего обертон. Тогда смотрим сам основной тон в спектре.
                                if let Some(x) = cents_at(&v[SR as usize / 3..], want).filter(|x| x.abs() < c.abs()) {
                                    each += &format!("({x:+.0})");
                                    c = x;
                                }
                            }
                            if c.abs() > worst.abs() {
                                worst = c;
                            }
                        }
                    }
                    let mean = loud.iter().sum::<f32>() / loud.len() as f32;
                    let mut held = String::new();
                    let mut keeps = true;
                    if HELD.contains(&s.id) {
                        let mut p = one(s.make(), s.home, BAR * 5);
                        p.parts[0].bars = 5;
                        let v = play(p, Bank::new());
                        let part = |a: f32, b: f32| {
                            let x = &v[(SR * a) as usize * 2..(SR * b) as usize * 2];
                            10.0 * (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).max(1e-9).log10()
                        };
                        let fall = part(8.0, 9.5) - part(1.0, 2.5);
                        keeps = fall > -9.0;
                        held = format!(", за 8 с {fall:+.0} дБ");
                    }
                    // Эффекты и пианино наоборот нарастают, в первые две секунды они и должны быть тихими.
                    let low = if s.id.starts_with("fx.") || s.id == "revpiano" { -46.0 } else { -34.0 };
                    let ok = worst.abs() < 30.0 && (low..=-12.0).contains(&mean) && keeps;
                    lines.push((ok, format!("{}: громкость {mean:.0} дБ, строй до {worst:+.0} центов ({}){held}", s.name, each.trim())));
                    if let Ok(mut g) = got.lock() {
                        g.push((s.name, lines));
                    }
                }
            });
        }
    });
    let mut got = got.into_inner().unwrap_or_default();
    got.sort_by_key(|g| list.iter().position(|s| s.name == g.0));
    out.extend(got.into_iter().flat_map(|g| g.1));
    // Сэмпл доигрывает до конца, даже если нота короткая. Петля прибоя не замолкает.
    let level = |name: &str, len: u32, a: f32, b: f32| {
        let Some(s) = catalog::by_name(name) else { return 0.0 };
        let mut p = one(s.make(), 60, len);
        p.parts[0].bars = p.parts[0].bars.max(len.div_ceil(BAR));
        let v = play(p, Bank::new());
        let x = v.get((SR * a) as usize * 2..(SR * b) as usize * 2).unwrap_or(&[]);
        (x.iter().map(|x| x * x).sum::<f32>() / x.len().max(1) as f32).sqrt()
    };
    let (hit, riser, sea) = (level("Impact", STEP, 1.0, 1.4), level("Noise riser", STEP, 3.0, 3.5), level("Sea", BAR * 8, 10.0, 15.0));
    out.push((hit > 0.01 && riser > 0.05 && sea > 0.01, format!("Сэмплы звучат до конца: взрыв {hit:.3}, нарастание {riser:.3}, прибой {sea:.3}")));
    for (k, kit) in KITS.iter().enumerate() {
        let mut line = String::new();
        let mut ok = true;
        for (d, name) in DRUMS.iter().enumerate() {
            let (pk, _, fin) = stats(&play(one(styles::hit(d as f32, k as f32), 60, STEP), Bank::new()));
            ok &= fin && (0.06..0.97).contains(&pk);
            line += &format!("{name} {pk:.2}  ");
        }
        out.push((ok, format!("Установка {kit}: {line}")));
    }
    out
}

/// Настройки канала из Advanced: шины, сайдчейн, арпеджиатор, панорама и высота отдельной ноты.
/// Слайды: высота приходит куда надо, нового удара и щелчков нет, живой звук и экспорт одинаковы.
fn slide_tests() -> Vec<(bool, String)> {
    use crate::slide::{Role, roles};
    let note = |t: u32, len: u32, key: u8, slide: u8| Note { t, len, key, vel: 0.8, slide, ..Note::default() };
    let mut out = vec![];
    let r = roles(&[note(0, PPQ, 60, 0), note(PPQ, PPQ, 67, 1), note(PPQ * 2, PPQ, 64, 2)], BAR);
    let chain = matches!(r[0], Role::Host { n: 2, end, turns } if end == PPQ * 3 && turns[0].dur == PPQ / 2 && turns[1].dur == PPQ);
    out.push((chain && r[1] == Role::Rider { host: 0, from: 60 } && r[2] == Role::Rider { host: 0, from: 67 }, "Слайды идут цепочкой".into()));
    let r = roles(&[note(0, STEP, 60, 0), note(BAR / 2, STEP, 67, 1)], BAR);
    out.push((r == [Role::Plain; 2], "Слайд без соседа звучит как обычная нота".into()));
    let r = roles(&[note(0, PPQ, 60, 0), note(0, PPQ, 67, 0), note(PPQ, PPQ, 69, 1), note(PPQ, PPQ, 62, 1)], BAR);
    out.push((r[2] == Role::Rider { host: 1, from: 67 } && r[3] == Role::Rider { host: 0, from: 60 }, "В аккорде каждая нота едет к ближней".into()));
    let mut v: Vec<Note> = [60, 62, 65, 69].map(|k| note(0, PPQ, k, 0)).to_vec();
    v.extend([note(PPQ, PPQ, 67, 1), note(PPQ, PPQ, 71, 1)]);
    let r = roles(&v, BAR);
    out.push((r[4] == Role::Rider { host: 2, from: 65 } && r[5] == Role::Rider { host: 3, from: 69 }, "Голоса аккорда не перекрещиваются".into()));

    let first = |k: InstKind| styles::preset(k, k.presets()[0].0);
    let mut kinds: Vec<(String, Instrument)> = [InstKind::Wave, InstKind::Fm, InstKind::Piano, InstKind::Pluck, InstKind::Sub, InstKind::Bell, InstKind::Organ, InstKind::Choir]
        .map(|k| (format!("{k:?}"), first(k)))
        .to_vec();
    // Ковбелл сам затихает раньше, чем кончится слайд, поэтому для замера он длиннее.
    kinds[5].1.p[4] = InstKind::Bell.defs()[4].max;
    for name in ["Concert grand", "Finger bass"] {
        kinds.push((name.into(), styles::preset(InstKind::Real, name)));
    }
    let two = |inst: &Instrument, slide: u8| {
        let mut p = one(inst.clone(), 48, BAR);
        let id = p.tracks[0].id;
        p.parts[0].notes.insert(id, vec![note(0, PPQ, 48, 0), note(PPQ, BAR - PPQ, 55, slide)]);
        p
    };
    let want = crate::dsp::key_hz(55.0);
    let mut worst = (0.0f32, String::new());
    let mut lost = vec![];
    for (name, inst) in &kinds {
        let v = play(two(inst, 1), Bank::new());
        // Два меандра ковбелла сбивают автокорреляцию, поэтому сначала смотрим на сам основной тон.
        let tail = &v[(SR * 0.9) as usize * 2..];
        let off = cents_at(tail, want).unwrap_or_else(|| 1200.0 * (pitch(tail, want * 0.6, want * 1.7) / want).log2()).abs();
        if off > worst.0 {
            worst = (off, name.clone());
        }
        let (_, loud, fine) = stats(&v[(SR * 0.8) as usize * 2..(SR * 1.1) as usize * 2]);
        if loud < 1e-3 || !fine {
            lost.push(name.clone());
        }
    }
    out.push((worst.0 < 40.0, format!("Слайд приходит в ноту у {} инструментов, хуже всех {} на {:.0} центов", kinds.len(), worst.1, worst.0)));
    out.push((lost.is_empty(), format!("После слайда звук не пропадает {lost:?}")));

    // Щелчок виден как излом: вторая разность волны прыгает выше, чем на ровной ноте.
    let bend = |v: &[f32], a: f32, b: f32| {
        let m: Vec<f32> = v[(SR * a) as usize * 2..(SR * b) as usize * 2].iter().step_by(2).copied().collect();
        m.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0.0, f32::max)
    };
    for k in [InstKind::Sub, InstKind::Pluck, InstKind::Organ, InstKind::Piano] {
        let v = play(two(&first(k), 1), Bank::new());
        let (calm, on_way) = (bend(&v, 0.3, 0.45).max(bend(&v, 0.8, 0.95)), bend(&v, 0.48, 0.78));
        out.push((on_way < calm * 1.6 + 1e-4, format!("Слайд без щелчков, {k:?}: {on_way:.4} против {calm:.4}")));
    }

    // Старт с середины попадает уже на новую высоту, живой звук повторяет экспорт.
    let p = two(&first(InstKind::Organ), 1);
    let run = |at: f64, secs: f32| {
        let sh = Shared::new();
        let mut e = Engine::new(SR, snap(p.clone(), Bank::new()));
        let id = e.first_part();
        e.cmd(Cmd::Play(Mode::Part(id), at));
        let mut v = vec![0.0f32; (SR * secs) as usize * 2];
        v.chunks_mut(960).for_each(|c| e.process(c, Some(&sh)));
        (v, sh.voices.load(std::sync::atomic::Ordering::Relaxed))
    };
    let (late, _) = run((PPQ * 2) as f64, 0.6);
    let hz = pitch(&late[9600..], want * 0.6, want * 1.7);
    out.push(((1200.0 * (hz / want).log2()).abs() < 15.0, format!("Старт после слайда: {hz:.1} Гц, цель {want:.1}")));
    let (live, voices) = run(0.0, 1.0);
    let file = play(p.clone(), Bank::new());
    let diff = live[BLK * 2..].iter().zip(&file).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    out.push((diff < 1e-3 && voices == 1, format!("Слайд вживую как в файле: разница {diff:.6}, голосов {voices}")));

    // Прежние версии: лишние уходят, одинаковые не пишутся, чужие файлы целы.
    let dir = std::env::temp_dir().join(format!("taktonia-check-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("my notes.takt"), b"x");
    let mut q = p;
    q.name = "a: b/c".into();
    let mut wrote = 0;
    for i in 0..20u64 {
        q.bpm = 100.0 + i as f32;
        wrote += io::keep_version(&dir, &q, 1000 + i * 10, 0).unwrap_or(false) as usize;
    }
    let again = io::keep_version(&dir, &q, 5000, 0).unwrap_or(true);
    q.bpm = 90.0;
    let soon = io::keep_version(&dir, &q, 1200, 120).unwrap_or(true);
    let list = io::versions(&dir);
    let newest = list.first().and_then(|x| io::load_project(&x.path).ok()).map_or(0.0, |x| x.bpm);
    let ok = wrote == 20 && !again && !soon && list.len() == 15 && newest == 119.0 && dir.join("my notes.takt").exists();
    out.push((ok, format!("Прежние версии: записано {wrote}, осталось {}, последняя {newest:.0}", list.len())));
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn channel_tests() -> Vec<(bool, String)> {
    let mut out = slide_tests();
    let tone = || one(styles::preset(InstKind::Sub, "Deep sub"), 60, BAR);
    let rms = |v: &[f32], a: f32, b: f32, side: usize| {
        let x = &v[(SR * a) as usize * 2..(SR * b) as usize * 2];
        (x.iter().skip(side).step_by(2).map(|x| x * x).sum::<f32>() / (x.len() / 2) as f32).sqrt()
    };
    // Посыл на шину с реверберацией оставляет хвост там, где сухой звук уже кончился.
    let mut p = one(styles::preset(InstKind::Sub, "Deep sub"), 60, STEP);
    p.ready();
    let dry = play(p.clone(), Bank::new());
    p.tracks[0].ch[ch::SEND] = 1.0;
    let wet = play(p.clone(), Bank::new());
    let (a, b) = (rms(&dry, 0.8, 1.2, 0), rms(&wet, 0.8, 1.2, 0));
    out.push((b > a * 20.0 + 1e-4, format!("Посыл на шину слышен: {a:.6} и {b:.6}")));
    // Экспорт считает дорожки порознь, живой звук вместе. Результат должен совпасть.
    let mut e = Engine::new(SR, snap(p, Bank::new()));
    let id = e.first_part();
    e.cmd(Cmd::Play(Mode::Part(id), 0.0));
    let mut live = vec![0.0f32; SR as usize * 2];
    live.chunks_mut(960).for_each(|c| e.process(c, None));
    let live = &live[BLK * 2..];
    let diff = live.iter().zip(&wet).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    out.push((diff < 2e-3, format!("Шины вживую и в файле звучат одинаково, расхождение {diff:.6}")));

    // Сайдчейн: сразу после удара тихо, к следующему уровень возвращается.
    let mut p = tone();
    let k = p.add_track("k", styles::hit(0.0, 2.0));
    p.tracks[k].mute = true;
    let kick = p.tracks[k].id;
    p.parts[0].notes.insert(kick, (0..4).map(|q| Note { t: q * PPQ, len: STEP, key: 60, vel: 1.0, ..Note::default() }).collect());
    p.tracks[0].duck = kick;
    p.tracks[0].ch[ch::DUCK] = 1.0;
    let v = play(p, Bank::new());
    let (low, high) = (rms(&v, 0.51, 0.55, 0), rms(&v, 0.9, 0.98, 0));
    out.push((low < high * 0.25, format!("Сайдчейн приседает под бочку: {low:.3} и {high:.3}")));

    // Панорама и высота одной ноты.
    let mut p = tone();
    let id = p.tracks[0].id;
    let base = |t: u32| Note { t, len: PPQ, key: 60, vel: 0.8, ..Note::default() };
    p.parts[0].notes.insert(id, vec![Note { pan: -1.0, ..base(0) }, Note { bend: 7.0, ..base(PPQ * 2) }, Note { mute: true, ..base(PPQ * 3 + STEP) }]);
    let v = play(p.clone(), Bank::new());
    let (l, r) = (rms(&v, 0.1, 0.4, 0), rms(&v, 0.1, 0.4, 1));
    out.push((l > 0.02 && r < l * 0.02, format!("Панорама одной ноты: слева {l:.3}, справа {r:.4}")));
    let want = crate::dsp::key_hz(67.0);
    let got = pitch(&v[(SR * 1.1) as usize * 2..], want * 0.6, want * 1.7);
    out.push(((1200.0 * (got / want).log2()).abs() < 15.0, format!("Высота одной ноты: {got:.1} Гц, цель {want:.1}")));
    out.push((rms(&v, 1.75, 1.95, 0) < 1e-3, "Выключенная нота молчит".into()));

    // Арпеджио вверх на две октавы: четыре шага дают четыре разные ноты по порядку.
    let mut p = one(styles::preset(InstKind::Sub, "Deep sub"), 60, BAR);
    let id = p.tracks[0].id;
    p.parts[0].notes.insert(id, [60u8, 67].map(|key| Note { t: 0, len: BAR, key, vel: 0.8, ..Note::default() }).to_vec());
    let c = &mut p.tracks[0].ch;
    (c[ch::ARP], c[ch::ARP_RATE], c[ch::ARP_OCT], c[ch::ARP_GATE]) = (1.0, 0.0, 2.0, 1.0);
    let v = play(p, Bank::new());
    let heard: Vec<i32> = (0..4)
        .map(|q| {
            let hz = pitch(&v[(SR * (q as f32 * 0.5 + 0.15)) as usize * 2..], 200.0, 1100.0);
            (69.0 + 12.0 * (hz / 440.0).log2()).round() as i32
        })
        .collect();
    out.push((heard == [60, 67, 72, 79], format!("Арпеджиатор играет по порядку {heard:?}")));

    // Одноголосный канал: вторая нота обрывает первую.
    let mut p = tone();
    p.tracks[0].inst = styles::preset(InstKind::Organ, InstKind::Organ.presets()[0].0);
    let id = p.tracks[0].id;
    p.parts[0].notes.insert(id, vec![Note { len: BAR, ..base(0) }, Note { key: 64, len: BAR - PPQ, ..base(PPQ) }]);
    let count = |p: Project| {
        let sh = Shared::new();
        let mut e = Engine::new(SR, snap(p, Bank::new()));
        let id = e.first_part();
        e.cmd(Cmd::Play(Mode::Part(id), 0.0));
        e.process(&mut vec![0.0; SR as usize * 2], Some(&sh));
        sh.voices.load(std::sync::atomic::Ordering::Relaxed)
    };
    let free = count(p.clone());
    p.tracks[0].ch[ch::VOICES] = 1.0;
    let mono = count(p);
    out.push((free == 2 && mono == 1, format!("Ограничение голосов: было {free}, стало {mono}")));

    // Файл из прошлой версии ничего не знает о каналах и шинах.
    let mut old = serde_json::to_value(tone()).unwrap_or_default();
    if let Some(o) = old.as_object_mut() {
        o.remove("buses");
        if let Some(t) = o["tracks"][0].as_object_mut() {
            t.remove("ch");
            t.remove("duck");
        }
    }
    let p = serde_json::from_value::<Project>(old).map(|mut p| {
        p.sanitize();
        p
    });
    out.push((p.is_ok_and(|p| p.tracks[0].ch.len() == CHANNEL.len() && p.buses.len() == BUSES), "Старые файлы открываются с каналами по умолчанию".into()));
    out
}

pub type Test<'a> = &'a mut dyn FnMut(bool, String);

/// Вся самопроверка или одна её часть.
pub fn run(part: Option<usize>) -> bool {
    let mut bad = 0;
    let mut test = |ok: bool, what: String| {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        bad += !ok as usize;
    };
    let parts: [fn(Test); 7] = [sounds, effects, timing, songs, cuts, crate::plugcheck::run, desk];
    for (_, f) in parts.iter().enumerate().filter(|x| part.is_none_or(|p| p == x.0 + 1)) {
        f(&mut test);
    }
    println!("\nОшибок: {bad}");
    bad == 0
}

/// Группы, заморозка и память о сыгранном.
fn desk(test: Test) {
    for (ok, what) in crate::recall::tests().into_iter().chain(crate::groups::tests()).chain(crate::ice::tests()).chain(crate::chords::tests()).chain(crate::takes::tests()).chain(crate::ring::tests()).chain(crate::align::tests()).chain(count_tests()).chain(crate::hum::tests()) {
        test(ok, what);
    }
}

/// Размеры такта и ход темпа.
fn timing(test: Test) {
    let tick = |m: u8, bar: u32| bar * METERS[m as usize].bar();
    // Начала звуков в секундах. Между соседними должно быть хотя бы 0,15 с тишины.
    let onsets = |v: &[f32]| {
        let (mut out, mut quiet) = (vec![], SR as usize);
        for (i, f) in v.chunks(2).enumerate() {
            if f[0].abs().max(f[1].abs()) > 0.003 {
                if quiet as f32 > SR * 0.15 {
                    out.push(i as f64 / SR as f64);
                }
                quiet = 0;
            } else {
                quiet += 1;
            }
        }
        out
    };
    let near = |a: &[f64], b: &[f64], by: f64| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < by);
    let live = |p: &Project, song: bool, at: f64, secs: f32, click: bool| {
        let mut e = Engine::new(SR, snap(p.clone(), Bank::new()));
        let id = e.first_part();
        e.cmd(Cmd::Metronome(click));
        e.cmd(Cmd::Play(if song { Mode::Song } else { Mode::Part(id) }, at));
        let mut v = vec![0.0f32; (SR * secs) as usize * 2];
        v.chunks_mut(960).for_each(|c| e.process(c, None));
        v
    };
    for (m, x) in METERS.iter().enumerate() {
        let mut p = one(styles::hit(7.0, 2.0), 60, STEP);
        p.meter = m as u8;
        p.parts[0].clips.push(Clip { bar: 0, len: 3, off: 0 });
        let bar = x.bar() as f64 / PPQ as f64 * 0.5;
        let want = [0.0, bar, bar * 2.0];
        let (file, looped) = (onsets(&play(p.clone(), Bank::new())), onsets(&live(&p, false, 0.0, bar as f32 * 2.9, false)));
        test(near(&file, &want, 0.001) && near(&looped, &want, 0.003), format!("Размер {}: такт длится {bar} с, начала {file:.3?}, в петле {looped:.3?}", x.name));
        p.parts[0].notes.clear();
        let v = live(&p, false, 0.0, bar as f32 * 2.0, true);
        let step = (x.unit as f32 / PPQ as f32 * 0.5 * SR) as usize;
        let loud: Vec<f32> = (0..x.count as usize + 1).map(|k| stats(&v[k * step * 2..(k * step + step / 2) * 2]).0).collect();
        let marks: String = loud.iter().map(|q| if *q > loud[0] * 0.97 { 'X' } else if *q > loud[0] * 0.7 { 'x' } else { '.' }).collect();
        test(loud[0] > 0.05 && marks == ["XxxxX", "XxxX", "X..x..X"][m], format!("Метроном {}: {marks}", x.name));
    }

    // Смена размера: такты остаются на местах, а то, что поместилось, возвращается обратно без изменений.
    let mut p = styles::build(&styles::STYLES[0]);
    p.autos = vec![AutoLane { target: Target::MasterVol, on: true, pts: vec![(0, 0.2), (BAR * 2 + PPQ, 0.8), (BAR * 5, 0.4)] }];
    let count = |p: &Project| p.parts.iter().flat_map(|x| x.notes.values()).map(Vec::len).sum::<usize>();
    let mut q = p.clone();
    let lost = edit::set_meter(&mut q, 1);
    let fits = q.parts.iter().all(|x| x.notes.values().flatten().all(|n| n.t < x.ticks(q.bar())));
    test(lost > 0 && count(&q) + lost == count(&p) && fits, format!("4/4 в 3/4: нот {}, не поместилось {lost}", count(&p)));
    let mut six = q.clone();
    test(edit::set_meter(&mut six, 2) == 0 && six.parts == q.parts, "3/4 в 6/8 меняет только сетку".into());
    edit::set_meter(&mut q, 0);
    let starts = |p: &Project| {
        let all = p.parts.iter().flat_map(|x| x.notes.iter().flat_map(move |(id, v)| v.iter().map(move |n| (x.id, *id, n.t, n.key))));
        all.filter(|n| n.2 % BAR < PPQ * 3).collect::<Vec<_>>()
    };
    let clips = |p: &Project| p.parts.iter().flat_map(|x| x.clips.clone()).collect::<Vec<_>>();
    test(starts(&q) == starts(&p) && q.autos[0].pts == p.autos[0].pts && clips(&q) == clips(&p), "Обратно в 4/4: ноты, блоки и линии на прежних местах".into());

    // Готовые идеи помещаются в любой размер.
    let mut rng = crate::dsp::Rng(3);
    let mut bad = vec![];
    for m in 0..METERS.len() as u8 {
        let p = Project { meter: m, ..styles::blank() };
        for _ in 0..60 {
            let prog = styles::random_prog(&p, &mut rng);
            let mut all = vec![styles::melody(&p, &prog, 4, 72, &mut rng), styles::random_chords(&p, 4, &mut rng), styles::random_bass(&p, 4, &mut rng)];
            all.extend([0, 1, 3].map(|k| styles::beat(k, 4, m, &mut rng)));
            let fine = |v: &Vec<Note>| !v.is_empty() && v.iter().all(|n| n.len > 0 && n.t + n.len <= tick(m, 4)) && v.iter().any(|n| n.t >= tick(m, 2));
            bad.extend(all.iter().enumerate().filter(|x| !fine(x.1)).map(|x| (METERS[m as usize].name, x.0)));
        }
    }
    bad.sort_unstable();
    bad.dedup();
    test(bad.is_empty(), format!("Мелодии, аккорды, басы и биты помещаются в размер {bad:?}"));

    // Часы против простого счёта мелкими шагами.
    let mut p = one(styles::hit(7.0, 2.0), 60, STEP);
    p.autos = vec![AutoLane { target: Target::Tempo, on: true, pts: vec![(BAR, 0.5), (BAR, 0.0), (BAR * 2, 0.0), (BAR * 4, 1.0), (BAR * 4, 0.3)] }];
    let lane = p.autos[0].clone();
    let bpm = p.bpm as f64;
    let slow = move |to: u32| (0..to * 8).map(|k| 7.5 / PPQ as f64 / (bpm * tempo::ratio(lane.at((k as f64 + 0.5) / 8.0).unwrap_or(0.5)))).sum::<f64>();
    let c = Clock::new(&p);
    let off = (0..=BAR * 6).step_by(48).map(|t| (c.sec(t as f64) - slow(t)).abs()).fold(0.0, f64::max);
    let back = (0..BAR * 6).step_by(7).map(|t| (c.tick(c.sec(t as f64)) - t as f64).abs()).fold(0.0, f64::max);
    test(off < 1e-4 && back < 1e-6, format!("Часы темпа: ошибка {off:.1e} с, туда и обратно {back:.1e} тика"));
    let at = [0, BAR + 1, BAR * 3, BAR * 5].map(|t| c.bpm(t as f64).round());
    test(at == [120.0, 60.0, 120.0, 96.0], format!("Темп по линии {at:?}"));

    // Ноты попадают туда, куда их ставит линия темпа: в файле, вживую и со старта с середины.
    let id = p.tracks[0].id;
    p.parts[0].bars = 6;
    p.parts[0].clips = vec![Clip { bar: 0, len: 6, off: 0 }];
    let beats: Vec<u32> = (0..24).map(|k| k * PPQ).collect();
    p.parts[0].notes.insert(id, beats.iter().map(|t| Note { t: *t, len: STEP, key: 60, vel: 1.0, ..Note::default() }).collect());
    let want: Vec<f64> = beats.iter().map(|t| slow(*t)).collect();
    let v = play(p.clone(), Bank::new());
    let got = onsets(&v);
    let worst = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    test(near(&got, &want, 0.001), format!("Ноты под линией темпа: {} из {}, хуже всех на {:.2} мс", got.len(), want.len(), worst * 1000.0));
    let end = slow(BAR * 6);
    test(v.len() as f64 / 2.0 / SR as f64 > end - 0.001, format!("Файл не короче трека: {:.2} с, трек {end:.2} с", v.len() as f32 / 2.0 / SR));
    let from = BAR * 2 + PPQ / 2;
    let got = onsets(&live(&p, true, from as f64, 5.0, false));
    let want: Vec<f64> = want.iter().map(|t| t - slow(from)).filter(|t| *t > 0.0 && *t < 4.9).collect();
    test(near(&got[..want.len().min(got.len())], &want, 0.003), format!("Старт с середины замедления: {got:.2?}"));

    // Ровная линия на половине темпа звучит так же, как сам этот темп. Здесь и скольжения, и эффекты в ритме.
    // При 113 ударах шаги сетки не попадают на целый отсчёт, иначе округление сдвигало бы удары на один отсчёт.
    let mut a = styles::build(&styles::STYLES[9]);
    let last = a.parts.len() - 1;
    for (i, x) in a.parts.iter_mut().enumerate() {
        x.clips = if i == last { vec![Clip { bar: 0, len: 4, off: 0 }] } else { vec![] };
    }
    a.autos.clear();
    a.bpm = 226.0;
    let mut b = a.clone();
    b.bpm = 113.0;
    a.autos = vec![AutoLane { target: Target::Tempo, on: true, pts: vec![(0, 0.0)] }];
    let (va, vb) = (play(a.clone(), Bank::new()), play(b, Bank::new()));
    let diff = va.iter().zip(&vb).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    test(va.len() == vb.len() && diff < 1e-3, format!("Линия на половине от 226 и просто темп 113: разница {diff:.6}"));
    // Петля на любом темпе не теряет первую ноту.
    let mut lost = vec![];
    for bpm in [77.0, 93.5, 113.0, 120.0, 139.0, 174.0] {
        let mut p = one(styles::hit(7.0, 2.0), 60, STEP);
        p.bpm = bpm;
        let got = onsets(&live(&p, false, 0.0, 960.0 / bpm - 0.1, false));
        let want: Vec<f64> = (0..4).map(|k| k as f64 * 240.0 / bpm as f64).collect();
        if !near(&got, &want, 0.003) {
            lost.push((bpm, got.len()));
        }
    }
    test(lost.is_empty(), format!("Паттерн по кругу не теряет первую ноту {lost:?}"));

    // Живой звук повторяет файл и на плавном замедлении.
    let mut p = one(styles::preset(InstKind::Organ, InstKind::Organ.presets()[0].0), 48, BAR);
    p.parts[0].bars = 2;
    p.parts[0].clips = vec![Clip { bar: 0, len: 2, off: 0 }];
    let id = p.tracks[0].id;
    let v = (0..8).map(|k| Note { t: k * PPQ, len: PPQ, key: 48 + k as u8, vel: 0.8, slide: (k % 3 == 1) as u8, ..Note::default() }).collect();
    p.parts[0].notes.insert(id, v);
    test(tempo::slow_end(&mut p) && p.autos[0].pts.last().is_some_and(|q| q.0 == BAR * 2 && (q.1 - 0.2).abs() < 1e-4), "Замедление в конце ставит точки".into());
    let (l, f) = (live(&p, true, 0.0, 4.0, false), play(p.clone(), Bank::new()));
    let diff = l[BLK * 2..].iter().zip(&f).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    test(diff < 0.02, format!("Замедление вживую как в файле: разница {diff:.5}"));

    // MIDI хранит размер и темп.
    a.meter = 2;
    a.autos[0].pts = vec![(0, 0.5), (BAR, 0.5), (BAR * 2, 0.1), (BAR * 2, 0.9)];
    match io::parse_midi(&io::midi_bytes(&a)) {
        Ok(m) => {
            let mut b = Project { meter: m.meter, ..Default::default() };
            tempo::from_steps(&mut b, &m.tempo);
            let end = (a.song_bars() * a.bar()) as f64;
            let (x, y) = (Clock::new(&a).sec(end), Clock::new(&b).sec(end));
            test(b.meter == 2 && (b.bpm - a.bpm).abs() < 0.1 && (x - y).abs() < x * 0.01, format!("MIDI: размер {}, темп {:.0}, длина {x:.2} с и {y:.2} с, смен темпа {}", b.meter().name, b.bpm, m.tempo.len()));
        }
        Err(e) => test(false, format!("MIDI со сменой темпа не читается: {e}")),
    }

    // Проекты прежних версий ничего не знают о размере.
    let text = serde_json::to_string(&Project::default()).unwrap_or_default();
    let old: Project = serde_json::from_str(&text).unwrap_or_default();
    let mut odd: Project = serde_json::from_str(&text.replacen("\"bpm\"", "\"meter\":9,\"bpm\"", 1)).unwrap_or_default();
    odd.sanitize();
    test(!text.contains("meter") && old.meter == 0 && odd.meter == 2, "Старые проекты открываются в 4/4".into());
}

/// Звук прямо на дорожке: обрезка, швы, растяжка и высота.
fn cuts(test: Test) {
    use crate::tape::{self, Cut};
    // Нота ля с тихими обертонами, чтобы было похоже на голос.
    let voice = |secs: f32| {
        let v: Vec<f32> = (0..(SR * secs) as usize)
            .map(|i| {
                let t = i as f64 / SR as f64 * 220.0 * std::f64::consts::TAU;
                ((t.sin() + 0.6 * (2.0 * t).sin() + 0.4 * (3.0 * t).sin() + 0.2 * (5.0 * t).sin()) * 0.2) as f32
            })
            .collect();
        Sample::new(SR, v.clone(), v)
    };
    let set = |cuts: Vec<Cut>| {
        let mut i = Instrument::new(InstKind::Sampler);
        i.sample = "s".into();
        let mut p = Project { bpm: 120.0, master_vol: 0.894_427_2, ..Default::default() };
        let k = p.add_track("t", i);
        p.tracks[k].vol = 0.894_427_2;
        p.tracks[k].cuts = cuts;
        p.next_id = 100;
        p
    };
    let with = |s: Sample| Bank::from([("s".to_string(), Arc::new(s))]);
    let mono = |v: &[f32]| v.iter().step_by(2).copied().collect::<Vec<f32>>();
    // Громкость кусочками по 50 мс: провал или щелчок сразу виден.
    let level = |v: &[f32]| v.chunks(SR as usize / 20 * 2).map(|c| stats(c).1).collect::<Vec<f32>>();

    let names = ["C:\\a 90bpm\\Loop 128 BPM.wav", "drums_87bpm_dry.mp3", "Bpm.wav", "song 2024.wav", "x999bpm.wav", "Луп 95-bpm.wav"].map(tape::named_bpm);
    test(names == [Some(128.0), Some(87.0), None, None, None, Some(95.0)], format!("Темп из имени файла: {names:?}"));
    let bump = |at: usize, v: f32| (0..100_000).map(|i| if i == at { v } else { 0.0 }).collect::<Vec<f32>>();
    let bumps = Sample::new(1000.0, bump(50_000, 0.7), bump(70_000, -0.5));
    let pk = tape::Peaks::new(&bumps);
    let seen = [pk.get(0.0, 100.0), pk.get(49.9, 50.1), pk.get(69.9, 70.1), pk.get(10.0, 20.0), pk.get(200.0, 300.0)];
    test(seen == [(-0.5, 0.7), (0.0, 0.7), (-0.5, 0.0), (0.0, 0.0), (0.0, 0.0)], format!("Волна показывает каждый пик: {seen:?}"));

    // Без растяжки запись доходит до выхода нетронутой.
    let bank = with(voice(3.0));
    let src = bank["s"].l.clone();
    let v = mono(&play(set(vec![Cut::new(1, PPQ, 3.0)]), bank.clone()));
    let at = SR as usize / 2;
    let body = &v[at + 200..at + SR as usize * 3 - 200];
    let g = body.iter().zip(&src[200..]).map(|(a, b)| a * b).sum::<f32>() / src[200..200 + body.len()].iter().map(|b| b * b).sum::<f32>();
    let diff = body.iter().zip(&src[200..]).map(|(a, b)| (a - b * g).abs()).fold(0.0, f32::max);
    test(diff < 2e-4 && (0.6..1.4).contains(&g) && v[..at - 2].iter().all(|x| x.abs() < 1e-6), format!("Кусок звучит как запись: разница {diff:.6}, усиление {g:.2}"));

    // Разрезанный на части звук не отличается от целого, даже когда части начинаются не на целом отсчёте.
    let c = Clock::flat(97.0);
    let mut list = vec![Cut::new(1, 10, 3.0)];
    let mut id = 10;
    for t in [101, 187, 333] {
        tape::split(&mut list, t, &mut id, &c);
    }
    let mut one_ = set(vec![Cut::new(1, 10, 3.0)]);
    one_.bpm = 97.0;
    let mut many = one_.clone();
    many.tracks[0].cuts.clone_from(&list);
    let (a, b) = (play(one_, bank.clone()), play(many, bank.clone()));
    let diff = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    test(list.len() == 4 && diff < 2e-3, format!("Швы не слышны: кусков {}, разница {diff:.5}", list.len()));

    // Растяжка: длина новая, высота прежняя, громкость ровная.
    for (name, speed) in [("вдвое медленнее", 0.5f32), ("на треть быстрее", 1.33), ("чуть медленнее", 0.93), ("вдвое быстрее", 2.0)] {
        let x = Cut { bpm: 120.0 / speed, ..Cut::new(1, 0, 3.0) };
        let p = set(vec![x]);
        let v = play(p, bank.clone());
        let want = 3.0 / speed;
        let lv = level(&v[..(want * SR) as usize * 2]);
        let inner = &lv[2..lv.len() - 2];
        let (lo, hi) = inner.iter().fold((9.0f32, 0.0f32), |m, x| (m.0.min(*x), m.1.max(*x)));
        let hz = pitch(&v[SR as usize..], 160.0, 300.0);
        let cents = 1200.0 * (hz / 220.0).log2();
        let after = stats(&v[((want + 0.02) * SR) as usize * 2..((want + 0.09) * SR) as usize * 2]).0;
        test(lo > hi * 0.8 && cents.abs() < 6.0 && after < 1e-3, format!("Растяжка {name}: высота {cents:+.1} цента, громкость {lo:.3}..{hi:.3}, после конца {after:.4}"));
    }
    // Высота: длина прежняя.
    for st in [-7.0f32, 5.0, 12.0] {
        let v = play(set(vec![Cut { pitch: st, ..Cut::new(1, 0, 3.0) }]), bank.clone());
        let want = 220.0 * 2f32.powf(st / 12.0);
        let cents = 1200.0 * (pitch(&v[SR as usize..], want * 0.7, want * 1.4) / want).log2();
        let lv = level(&v[..(2.9 * SR) as usize * 2]);
        let (lo, hi) = lv[2..].iter().fold((9.0f32, 0.0f32), |m, x| (m.0.min(*x), m.1.max(*x)));
        test(cents.abs() < 8.0 && lo > hi * 0.75, format!("Высота {st:+} полутонов: мимо на {cents:+.1} цента, громкость {lo:.3}..{hi:.3}"));
    }
    // Удары после растяжки остаются в ритме.
    let mut hits = vec![0.0f32; SR as usize * 4];
    for b in 0..8 {
        for i in 0..2000 {
            hits[b * SR as usize / 2 + 480 + i] += (i as f32 * 0.35).sin() * (-(i as f32) / 300.0).exp() * 0.8;
        }
    }
    let hits = with(Sample::new(SR, hits.clone(), hits));
    for speed in [0.8f32, 1.25] {
        let v = play(set(vec![Cut { bpm: 120.0 / speed, ..Cut::new(1, 0, 4.0) }]), hits.clone());
        let mut found: Vec<f32> = vec![];
        for (i, x) in v.iter().step_by(2).enumerate() {
            let t = i as f32 / SR;
            if x.abs() > 0.2 && found.last().is_none_or(|l| t - l > 0.15) {
                found.push(t);
            }
        }
        let worst = found.iter().enumerate().map(|(k, t)| (t - (k as f32 * 0.5 + 0.01) / speed).abs()).fold(0.0, f32::max);
        test(found.len() == 8 && worst < 0.013, format!("Удары при скорости {speed}: {} из 8, хуже всех на {:.1} мс", found.len(), worst * 1000.0));
    }

    // Удар остаётся ударом: не двоится, не приходит раньше времени и не теряет силу.
    let mut rng = crate::dsp::Rng(5);
    let hit: Vec<f32> = (0..6000).map(|i| (rng.unit() * 2.0 - 1.0) * 0.4 * (-(i as f32) / 500.0).exp() + (i as f32 * 0.012).sin() * 0.5 * (-(i as f32) / 1800.0).exp()).collect();
    let mut row = vec![0.0f32; SR as usize * 4];
    for b in 0..16 {
        hit.iter().enumerate().for_each(|(i, x)| row[b * SR as usize / 4 + 700 + i] += x);
    }
    let row = Sample::new(SR, row.clone(), row);
    let found = tape::attacks(&row);
    let late = found.iter().enumerate().map(|(b, x)| (*x as f32 - (b as f32 * SR / 4.0 + 700.0)).abs()).fold(0.0, f32::max) / SR * 1000.0;
    test(found.len() == 16 && late < 1.5, format!("В записи найдено ударов {} из 16, хуже всех на {late:.2} мс", found.len()));
    let calm = tape::attacks(&voice(3.0)).len();
    test(calm <= 1, format!("В ровной ноте ударов нет: {calm}"));
    let row = with(row);
    for speed in [0.7f32, 0.87, 1.15, 1.5] {
        let v = mono(&play(set(vec![Cut { bpm: 120.0 / speed, ..Cut::new(1, 0, 4.0) }]), row.clone()));
        let power = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>();
        let ms = |t: f32| (t * SR / 1000.0) as usize;
        let own = [power(&hit[..ms(4.0)]), power(&hit[ms(12.0)..ms(40.0)])];
        let (mut early, mut first, mut after) = (0.0f32, 9.0f32, 0.0f32);
        for b in 1..16 {
            let at = ((b as f32 * 0.25 * SR + 700.0) / speed) as usize;
            early = early.max(power(&v[at - ms(30.0)..at - ms(3.0)]) / own[0]);
            first = first.min(power(&v[at - ms(3.0)..at + ms(5.0)]) / own[0]);
            after = after.max(power(&v[at + ms(12.0)..at + ms(40.0)]) / own[1]);
        }
        test(early < 0.12 && first > 0.6 && after < 2.0, format!("Удары на скорости {speed}: раньше времени {early:.3}, начало {first:.2}, следом {after:.2} от настоящего"));
    }

    // Кусок в темпе держит длину в тактах, обычный держит секунды. То же под линией темпа.
    let mut p = set(vec![Cut { bpm: 120.0, ..Cut::new(1, 0, 4.0) }, Cut::new(2, BAR * 4, 4.0)]);
    p.autos = vec![AutoLane { target: Target::Tempo, on: true, pts: vec![(0, 0.0), (BAR * 6, 1.0)] }];
    let c = Clock::new(&p);
    let ends = [p.tracks[0].cuts[0].end(&c), c.sec(p.tracks[0].cuts[1].end(&c)) - c.sec((BAR * 4) as f64)];
    test((ends[0] - (BAR * 2) as f64).abs() < 1e-6 && (ends[1] - 4.0).abs() < 1e-6, format!("Длина под линией темпа: {:.1} тика и {:.3} с", ends[0], ends[1]));

    // Живой звук повторяет файл, старт с середины попадает в то же место записи, остановка не оставляет хвоста.
    let run = |p: &Project, at: f64, secs: f32| {
        let sh = Shared::new();
        let mut e = Engine::new(SR, snap(p.clone(), bank.clone()));
        e.cmd(Cmd::Play(Mode::Song, at));
        let mut v = vec![0.0f32; (SR * secs) as usize * 2];
        v.chunks_mut(960).for_each(|c| e.process(c, Some(&sh)));
        e.cmd(Cmd::Stop);
        let mut tail = vec![0.0f32; 9600];
        e.process(&mut tail, Some(&sh));
        (v, stats(&tail[4800..]).0)
    };
    let p = set(vec![Cut { bpm: 100.0, fade: [0.5, 0.3], db: -3.0, ..Cut::new(1, PPQ, 2.0) }, Cut { pitch: 3.0, ..Cut::new(2, BAR * 2, 1.0) }]);
    let (l, tail) = run(&p, 0.0, 5.0);
    let f = play(p.clone(), bank.clone());
    let diff = l[BLK * 2..].iter().zip(&f).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    test(diff < 0.01 && tail < 1e-4, format!("Куски вживую как в файле: разница {diff:.5}, после остановки {tail:.6}"));
    let p = set(vec![Cut::new(1, 0, 3.0)]);
    let (m, _) = run(&p, (PPQ * 2) as f64, 1.0);
    let m = mono(&m);
    let diff = (400..40000).map(|i| (m[i + BLK] - src[SR as usize + i] * g).abs()).fold(0.0, f32::max);
    test(diff < 1e-3, format!("Старт с середины записи: разница {diff:.5}"));

    // Правка кусков не теряет и не сдвигает звук.
    let mut rng = crate::dsp::Rng(9);
    let mut bad = vec![];
    for round in 0..400 {
        let mut p = set(vec![]);
        p.bpm = 60.0 + rng.below(150) as f32;
        if rng.chance(0.5) {
            p.autos = vec![AutoLane { target: Target::Tempo, on: true, pts: vec![(0, rng.unit()), (BAR * 3, rng.unit()), (BAR * 8, rng.unit())] }];
        }
        let c = Clock::new(&p);
        let mut v = vec![];
        for k in 0..4 {
            let x = Cut { from: rng.unit() as f64, bpm: if rng.chance(0.5) { 60.0 + rng.below(100) as f32 } else { 0.0 }, ..Cut::new(k + 1, rng.below(3000) as u32, 0.5 + rng.unit() as f64 * 5.0) };
            tape::put(&mut v, x, &mut p.next_id, &c);
        }
        // Где звучит какая секунда записи: после разреза всё должно остаться на месте.
        let map = |v: &[Cut], t: f64| v.iter().find(|x| t >= x.t as f64 + 1.0 && t < x.end(&c) - 1.0).map(|x| x.src(t, &c));
        let before = v.clone();
        let at = rng.below(3500) as u32;
        tape::split(&mut v, at, &mut p.next_id, &c);
        let same = (0..200).map(|k| k as f64 * 25.3).all(|t| match (map(&before, t), map(&v, t)) {
            (Some(a), Some(b)) => (a - b).abs() < 1e-6,
            (Some(_), None) => (t - at as f64).abs() < 2.0,
            (None, None) => true,
            _ => false,
        });
        let apart = v.windows(2).all(|w| w[0].end(&c) <= w[1].t as f64 + 1.0);
        let mut ids: Vec<u32> = v.iter().map(|x| x.id).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut e = v.clone();
        if let Some(x) = e.last_mut() {
            let (t0, end) = (x.t, x.end(&c));
            x.trim_left(t0 + 40, &c);
            x.trim_left(t0, &c);
            x.stretch(end + 50.0, &c);
            x.trim_right(end, 99.0, &c);
        }
        if !same || !apart || ids.len() != v.len() || !e.iter_mut().all(Cut::sanitize) {
            bad.push((round, same, apart));
        }
        p.tracks[0].cuts = v;
        let bars = p.song_bars();
        edit::insert_bars(&mut p, 1, 2);
        edit::remove_bars(&mut p, 1, 2);
        edit::double_song(&mut p);
        if !p.tracks[0].cuts.iter_mut().all(Cut::sanitize) || p.song_bars() < bars {
            bad.push((round, true, false));
        }
    }
    bad.truncate(5);
    test(bad.is_empty(), format!("Правка кусков не теряет звук {bad:?}"));
    let p = set(vec![Cut { bpm: 90.0, ..Cut::new(1, 5, 2.0) }]);
    let text = serde_json::to_string(&p).unwrap_or_default();
    let back: Project = serde_json::from_str(&text).unwrap_or_default();
    test(back.tracks[0].cuts == p.tracks[0].cuts && !serde_json::to_string(&one(styles::hit(1.0, 1.0), 60, 9)).unwrap_or_default().contains("cuts"), "Куски сохраняются, проекты без них прежние".into());
    // Цена растяжки.
    let p = set((0..8).map(|k| Cut { bpm: 90.0, pitch: 2.0, ..Cut::new(k + 1, k * BAR, 1.4) }).collect());
    let mut e = Engine::new(SR, snap(p, bank.clone()));
    e.cmd(Cmd::Play(Mode::Song, 0.0));
    let (t, mut b) = (std::time::Instant::now(), [0.0f32; 512]);
    (0..(SR * 8.0) as usize / 256).for_each(|_| e.process(&mut b, None));
    let load = t.elapsed().as_secs_f32() / 8.0 * 100.0;
    test(load < 5.0, format!("Растянутая дорожка занимает {load:.2}% одного ядра"));
}

/// Описания, инструменты и строй.
fn sounds(test: Test) {
    // Переводы: таблица цела, и в ней есть все строки из описаний.
    let table = crate::lang::problems();
    test(table.is_empty(), format!("Таблица переводов без ошибок {table:?}"));
    let mut words: Vec<&str> = vec!["kHz", "Hz", "ms", "s", "st", "dB"];
    words.extend(NOTE_NAMES);
    words.extend(SCALES.iter().map(|x| x.0));
    words.extend(DRUMS);
    words.extend(KITS);
    words.extend((0..catalog::PAGES).flat_map(|k| [catalog::page(k).0, catalog::page(k).1]));
    words.extend(catalog::sounds().map(|s| s.name));
    let mut defs: Vec<&PDef> = vec![];
    for k in InstKind::ALL {
        words.extend([k.title(), k.about()]);
        words.extend(k.presets().iter().map(|x| x.0));
        defs.extend(k.defs());
    }
    for k in FxKind::ALL {
        words.extend([k.title(), k.about()]);
        defs.extend(k.defs());
    }
    defs.extend(&CHANNEL);
    for d in defs {
        words.extend([d.group, d.name, d.hint]);
        if let Unit::Choice(c) = d.unit {
            words.extend(c);
        }
    }
    let songs: Vec<Project> = (0..styles::cards().len()).map(styles::template).collect();
    for (x, p) in styles::cards().iter().zip(&songs) {
        words.extend([x.name, x.about]);
        words.extend(p.tracks.iter().map(|t| t.name.as_str()));
        words.extend(p.parts.iter().map(|t| t.name.as_str()));
    }
    let lost: std::collections::BTreeSet<&str> = words.into_iter().filter(|w| w.bytes().any(|b| b.is_ascii_alphabetic()) && !crate::lang::known(w)).collect();
    test(lost.is_empty(), format!("Все описания переведены {lost:?}"));
    for (ok, what) in real_tests() {
        test(ok, what);
    }
    // Проект из прошлой версии: барабаны синтезированные, пусть такими и остаются.
    let mut old = one(styles::drum(1.0), 60, STEP);
    old.tracks[0].inst.p.truncate(5);
    old.sanitize();
    test(old.tracks[0].inst.p[5] == 2.0 && old.tracks[0].inst.patch().is_none(), "Старые проекты звучат по-старому".into());
    let odd: Vec<u8> = (0..128).filter(|n| catalog::to_midi(&catalog::for_midi(*n)).is_none()).collect();
    test(odd.is_empty(), format!("Все 128 инструментов MIDI узнаются {odd:?}"));
    for kind in InstKind::ALL {
        for (name, _) in kind.presets() {
            let key = if kind == InstKind::Sub || name.to_lowercase().contains("bass") { 36 } else { 60 };
            let v = play(one(styles::preset(kind, name), key, PPQ * 3), Bank::new());
            let (pk, _, fin) = stats(&v);
            let rms = 10.0 * (v[..SR as usize * 2].iter().map(|x| x * x).sum::<f32>() / SR / 2.0).max(1e-9).log10();
            test(fin && pk > 0.08 && pk < 0.97, format!("{} / {name}: пик {pk:.2}, громкость {rms:.0} дБ", kind.title()));
        }
    }
    // Инструменты должны попадать в ноты.
    let tuned = [
        (InstKind::Wave, "Soft lead", 60),
        (InstKind::Wave, "Supersaw", 60),
        (InstKind::Fm, "FM piano", 60),
        (InstKind::Piano, "Digital grand", 48),
        (InstKind::Piano, "Digital grand", 72),
        (InstKind::Pluck, "Guitar", 40),
        (InstKind::Pluck, "Guitar", 60),
        (InstKind::Pluck, "Guitar", 76),
        (InstKind::Sub, "Deep sub", 36),
        (InstKind::Bell, "Phonk cowbell", 48),
        (InstKind::Bell, "Phonk cowbell", 72),
        (InstKind::Bell, "Long cowbell", 60),
        (InstKind::Choir, "Solo voice", 60),
    ];
    for (kind, name, key) in tuned {
        let mut i = styles::preset(kind, name);
        if kind == InstKind::Wave {
            i.p[16] = 0.0;
        }
        if kind == InstKind::Choir {
            i.p[3] = 0.0;
        }
        if kind == InstKind::Bell {
            // Верхний тон нарочно фальшивит, на ноте стоит нижний.
            i.p[1] = 0.0;
        }
        let v = play(one(i, key, PPQ * 3), Bank::new());
        let want = crate::dsp::key_hz(key as f32);
        let got = pitch(&v[SR as usize / 3..], want * 0.7, want * 1.6);
        let cents = 1200.0 * (got / want).log2();
        test(cents.abs() < 14.0, format!("Строй {} / {name}, нота {}: {cents:+.1} цента", kind.title(), key_name(key)));
    }
}

/// Эффекты, сэмплер, правка нот и файлы.
fn effects(test: Test) {
    for fx in FxKind::ALL {
        for (label, extreme) in [("обычно", None), ("всё на минимум", Some(0.0)), ("всё на максимум", Some(1.0))] {
            let mut p = one(styles::preset(InstKind::Wave, "Supersaw"), 60, PPQ * 3);
            let mut f = p.make_fx(fx);
            if let Some(x) = extreme {
                f.p = fx.defs().iter().map(|d| d.denorm(x)).collect();
            }
            p.tracks[0].fx.push(f);
            let (pk, _, fin) = stats(&play(p, Bank::new()));
            test(fin && pk < 0.995 && (extreme.is_some() || pk > 0.05), format!("Эффект {} ({label}): пик {pk:.2}", fx.title()));
        }
    }
    // Сэмплер и автотюн: фальшивая нота должна подтянуться к ладу.
    let bank = Bank::from([("s".to_string(), Arc::new(sine(452.0, 1.6)))]);
    let mut i = Instrument::new(InstKind::Sampler);
    i.sample = "s".into();
    let p = one(i, 60, PPQ * 4);
    let raw = pitch(&play(p.clone(), bank.clone())[40000..], 300.0, 700.0);
    test((raw - 452.0).abs() < 1.5, format!("Сэмплер играет без изменений: {raw:.1} Гц из 452"));
    let mut q = p.clone();
    let mut miss = 0;
    for (scale, root) in (0..SCALES.len()).flat_map(|s| (0..12u8).map(move |r| (s, r))) {
        (q.scale, q.root) = (scale, root);
        let own: Vec<u8> = (36..=96).filter(|k| q.in_scale(*k)).collect();
        miss += own.iter().flat_map(|a| own.iter().map(move |b| (*a, *b))).filter(|(a, b)| q.scale_step(*a, q.steps_between(*a, *b)) != *b).count();
    }
    test(miss == 0, format!("Группа нот едет по ступеням лада и попадает в нужную строку, ошибок {miss}"));
    q.scale = 0;
    q.root = 9;
    let f = q.make_fx(FxKind::Tune);
    q.tracks[0].fx.push(f);
    let got = pitch(&play(q, bank)[40000..], 300.0, 700.0);
    test((got - 440.0).abs() < 4.0, format!("Автотюн: 452 Гц стало {got:.1}, цель 440"));

    // Ноты стартуют точно в сетке.
    let mut p = one(styles::hit(7.0, 2.0), 60, STEP);
    let id = p.tracks[0].id;
    p.parts[0].notes.insert(id, vec![Note { t: BAR / 2, len: STEP, key: 60, vel: 1.0, ..Note::default() }]);
    let v = play(p, Bank::new());
    let at = v.iter().position(|x| x.abs() > 0.003).unwrap_or(0) / 2;
    test((at as i32 - 48000).abs() < 40, format!("Точность старта: сэмпл {at}, цель 48000"));

    for (ok, what) in channel_tests().into_iter().chain(crate::edit::tests()).chain(crate::pieces::tests()).chain(crate::undertow::tests()).chain(crate::banners::tests()).chain(crate::ui::intro::tests()).chain(crate::ui::files::tests()) {
        test(ok, what);
    }

    // Сохранение, MIDI и WAV туда и обратно.
    let src = styles::build(&styles::STYLES[0]);
    let json = serde_json::to_vec(&src).unwrap_or_default();
    let mut back: Project = serde_json::from_slice(&json).unwrap_or_default();
    back.sanitize();
    test(back.tracks.len() == src.tracks.len() && back.parts == src.parts, "Проект сохраняется и открывается без потерь".into());
    let midi = io::parse_midi(&io::midi_bytes(&src));
    let count = |v: &io::MidiFile| v.tracks.iter().map(|t| t.notes.len()).sum::<usize>();
    let want: usize = src.parts.iter().map(|x| x.notes.values().map(Vec::len).sum::<usize>() * x.clips.iter().map(|c| (c.len / x.bars) as usize).sum::<usize>()).sum();
    let got = midi.as_ref().map(count).unwrap_or(0);
    test(got == want, format!("MIDI туда и обратно: {got} нот из {want}"));
    let s = sine(300.0, 0.1);
    let inter: Vec<f32> = s.l.iter().flat_map(|x| [*x, *x]).collect();
    let w = io::parse_wav(&io::wav_bytes(&inter, 48000));
    test(w.is_ok_and(|w| w.l.len() == s.l.len() && w.l.iter().zip(&s.l).all(|(a, b)| (a - b).abs() < 1e-4)), "WAV туда и обратно".into());
    // MP3 через кодеки Windows: каналы на местах, высота и длина прежние, прерванная запись не оставляет файла.
    let two: Vec<f32> = (0..44100 * 3).flat_map(|i| [440.0, 660.0].map(|hz: f32| (i as f64 * hz as f64 / 44100.0 * std::f64::consts::TAU).sin() as f32 * 0.95)).collect();
    let dir = std::env::temp_dir().join(format!("taktonia-mp3-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let (file, none, junk) = (dir.join("проба звука.mp3"), dir.join("нет.mp3"), dir.join("мусор.mp3"));
    let wrote = media::write_mp3(&file, &two, 44100, &|_| true);
    let stopped = media::write_mp3(&none, &two, 44100, &|k| k < 0.5);
    let size = std::fs::metadata(&file).map_or(0, |m| m.len());
    match io::read_sound(&file) {
        Ok(x) => {
            let hz = |v: &[f32], lo: f32, hi: f32| pitch(&v[8000..].iter().flat_map(|q| [*q, *q]).collect::<Vec<_>>(), lo, hi) * x.sr / SR;
            let (l, r, secs) = (hz(&x.l, 350.0, 600.0), hz(&x.r, 550.0, 800.0), x.l.len() as f32 / x.sr);
            let peak = x.l.iter().chain(&x.r).fold(0.0f32, |m, q| m.max(q.abs()));
            let ok = wrote == Ok(true) && (l - 440.0).abs() < 1.5 && (r - 660.0).abs() < 2.5 && (secs - 3.0).abs() < 0.1 && peak > 0.8 && peak < 1.0;
            test(ok, format!("MP3 туда и обратно: {l:.1} и {r:.1} Гц, {secs:.3} с, пик {peak:.2}, {} КБ", size / 1024));
        }
        Err(e) => test(false, format!("MP3 не читается: {e}, запись {wrote:?}")),
    }
    test(stopped == Ok(false) && !none.exists(), format!("Прерванный MP3 не оставляет файла {stopped:?}"));
    let _ = std::fs::write(&junk, (0..5000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect::<Vec<u8>>());
    test(io::read_sound(&junk).is_err() && io::read_sound(&dir.join("нет такого.mp3")).is_err(), "Мусор вместо MP3 даёт ошибку, а не звук".into());
    let _ = std::fs::remove_dir_all(&dir);
    // Мусор вместо файла не должен ронять программу.
    let mut rng = crate::dsp::Rng(5);
    for _ in 0..3000 {
        let mut d = if rng.chance(0.5) { io::midi_bytes(&one(styles::drum(0.0), 60, 24)) } else { io::wav_bytes(&inter[..64], 48000) };
        for _ in 0..4 {
            let i = rng.below(d.len());
            d[i] = rng.bits() as u8;
        }
        let _ = io::parse_midi(&d);
        let _ = io::parse_wav(&d);
    }
    test(true, "Повреждённые файлы не роняют программу".into());

}

/// Готовые треки целиком.
fn songs(test: Test) {
    // Стили целиком и запас по скорости.
    // По очереди: рендер сам занимает все ядра, вместе они мешали бы друг другу.
    for (i, s) in styles::cards().iter().enumerate() {
        let t = std::time::Instant::now();
        let v = play(styles::template(i), Bank::new());
        let (took, secs) = (t.elapsed().as_secs_f32(), v.len() as f32 / 2.0 / SR);
        let (pk, rms, fin) = stats(&v);
        let ok = fin && pk > 0.3 && pk < 0.995 && rms > if i < styles::STYLES.len() { 0.05 } else { 0.03 } && took < secs / 4.0;
        test(ok, format!("Стиль {}: {secs:.0} с музыки за {took:.1} с, пик {pk:.2}, громкость {rms:.3}", s.name));
    }
}

/// Замер: какую долю одного ядра занимает каждый инструмент и эффект.
pub fn bench() {
    let secs = 8.0;
    let time = |p: Project| {
        let mut e = Engine::new(SR, snap(p, Bank::new()));
        let id = e.first_part();
        e.cmd(Cmd::Play(Mode::Part(id), 0.0));
        let mut b = [0.0f32; 512];
        let t = std::time::Instant::now();
        for _ in 0..(SR * secs) as usize / 256 {
            e.process(&mut b, None);
        }
        t.elapsed().as_secs_f32() / secs * 100.0
    };
    let chord = |i: Instrument| {
        let mut p = one(i, 60, BAR);
        let id = p.tracks[0].id;
        p.parts[0].notes.insert(id, [48, 55, 60, 64].map(|k| Note { t: 0, len: BAR, key: k, vel: 0.8, ..Note::default() }).to_vec());
        p
    };
    for k in InstKind::ALL.into_iter().filter(|k| *k != InstKind::Sampler) {
        let name = match k {
            InstKind::Real => "Concert grand",
            InstKind::Wave => "Supersaw",
            _ => k.presets()[0].0,
        };
        println!("{:<14} 4 ноты: {:.2}%", k.title(), time(chord(styles::preset(k, name))));
    }
    let base = time(chord(styles::preset(InstKind::Sub, "Deep sub")));
    for fx in FxKind::ALL {
        let mut p = chord(styles::preset(InstKind::Sub, "Deep sub"));
        let f = p.make_fx(fx);
        p.tracks[0].fx.push(f);
        println!("{:<14} {:.2}%", fx.title(), time(p) - base);
    }
    for (i, s) in styles::cards().iter().enumerate() {
        let p = styles::template(i);
        let last = p.parts.len() - 1;
        let mut q = p.clone();
        q.parts = vec![p.parts[last].clone()];
        let mut quiet = q.clone();
        quiet.parts[0].notes.clear();
        println!("{:<14} припев {:.1}%, тишина {:.1}%", s.name, time(q), time(quiet));
    }
}

pub fn render_style(path: &str, idx: usize) {
    let v = play(styles::template(idx), Bank::new());
    if let Err(e) = io::write_safe(std::path::Path::new(path), &io::wav_bytes(&v, SR as u32)) {
        eprintln!("{e}");
    }
}
