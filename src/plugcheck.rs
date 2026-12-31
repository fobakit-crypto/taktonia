//! Самопроверка плагинов на тестовом плагине из папки `testplug`.
//! Где он лежит, говорит переменная TAKTONIA_TESTPLUG: в папке Good исправный, в папке Bad сломанные.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Instant;

use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{s, w};

use crate::check::{SR, Test, cents_at};
use crate::engine::*;
use crate::model::*;
use crate::params::*;
use crate::plug::{self, Blob, Plug, Rack, Vst};

const LEVEL: u32 = 100;
const OCTAVE: u32 = 101;
const PEAK: u32 = 102;
const BREAK: u32 = 103;
const GAIN: u32 = 100;
const AHEAD: u32 = 101;

/// Что плагин заметил неправильного и сколько его объектов ещё живо.
fn inside() -> (String, i32) {
    unsafe {
        let Ok(h) = GetModuleHandleW(w!("Taktonia Test.vst3")) else { return ("файл не загружен".into(), -1) };
        let (Some(f), Some(a)) = (GetProcAddress(h, s!("Faults")), GetProcAddress(h, s!("Alive"))) else { return ("нет отчёта".into(), -1) };
        let f: unsafe extern "system" fn(*mut u8, i32) -> i32 = std::mem::transmute(f);
        let a: unsafe extern "system" fn() -> i32 = std::mem::transmute(a);
        let mut b = vec![0u8; 4096];
        let n = f(b.as_mut_ptr(), b.len() as i32) as usize;
        (String::from_utf8_lossy(&b[..n]).into_owned(), a())
    }
}

fn rack(p: &Project) -> Rack {
    p.plugs().filter_map(|(id, v)| Some((id, Plug::open(v, SR, true).ok()?))).collect()
}

fn snap(p: &Project, r: &Rack) -> Snapshot {
    Snapshot::new(p.clone(), Arc::new(Bank::new()), Arc::default()).with(r)
}

fn mix(p: &Project, r: &Rack, sr: f32) -> Vec<f32> {
    render(snap(p, r), sr, &AtomicU32::new(0), &AtomicBool::new(false)).unwrap_or_default()
}

fn play(p: &Project) -> Vec<f32> {
    mix(p, &rack(p), SR)
}

/// Самое большое расхождение двух звуков. Второй умножается на `k`.
fn diff(a: &[f32], b: &[f32], k: f32) -> f32 {
    let at = |v: &[f32], i: usize| v.get(i).copied().unwrap_or(0.0);
    (0..a.len().max(b.len())).map(|i| (at(a, i) - at(b, i) * k).abs()).fold(0.0, f32::max)
}

/// Первый слышный отсчёт.
fn onset(v: &[f32]) -> usize {
    v.iter().position(|x| x.abs() > 1e-3).map_or(usize::MAX, |i| i / 2)
}

fn peak(v: &[f32], a: f32, b: f32) -> f32 {
    let k = |t: f32| ((t * SR) as usize * 2).min(v.len());
    v[k(a)..k(b)].iter().fold(0.0, |m, x| m.max(x.abs()))
}

pub fn run(test: Test) {
    let Some(dir) = std::env::var_os("TAKTONIA_TESTPLUG").map(PathBuf::from) else {
        println!("     Плагины не проверены: переменная TAKTONIA_TESTPLUG не указывает на тестовый плагин");
        return;
    };
    let good = dir.join("Good").join("Taktonia Test.vst3");
    let list = plug::classes(&good).unwrap_or_default();
    let seen: Vec<_> = list.iter().map(|c| (c.name.as_str(), c.maker.as_str(), c.synth)).collect();
    test(seen == [("Test Synth", "Тест Taktonia", true), ("Test Delay", "Тест Taktonia", false)], format!("Плагин: список в файле {seen:?}"));
    if list.len() != 2 {
        return;
    }
    let vst = |i: usize| Vst { path: good.to_string_lossy().into(), cid: list[i].cid.clone(), name: list[i].name.clone(), maker: list[i].maker.clone(), state: Blob::default() };
    let (synth, delay) = (vst(0), vst(1));

    // Дорожка с нотой ля первой октавы от второй доли до третьей.
    let song = |tracks: usize| {
        let mut p = Project { bpm: 120.0, master_vol: 0.894_427_2, ..Default::default() };
        let x = p.add_part("p", 1);
        for _ in 0..tracks {
            let i = p.add_track("t", Instrument::plugin(synth.clone()));
            p.tracks[i].vol = 0.894_427_2;
            let id = p.tracks[i].id;
            p.parts[x].notes.insert(id, vec![Note { t: BAR / 4, len: BAR / 4, key: 69, vel: 0.8, ..Note::default() }]);
        }
        p
    };
    let fx = |p: &mut Project, ahead: Option<f64>| {
        let mut f = p.make_fx(FxKind::Plugin);
        let mut v = delay.clone();
        if let Some(a) = ahead {
            let x = Plug::open(&v, SR, true).ok().unwrap();
            x.set(AHEAD, a);
            v.state = x.state();
        }
        f.vst = Some(Box::new(v));
        f
    };

    // ---------- Ноты ----------
    let one = song(1);
    let base = play(&one);
    let at = onset(&base);
    test(at.abs_diff(24000) <= 1, format!("Плагин: нота начинается на отсчёте {at}, должна на 24000"));
    let c = cents_at(&base[24000 * 2..46000 * 2], 440.0);
    test(c.is_some_and(|c| c.abs() < 6.0), format!("Плагин: строй ля, отклонение {c:?} центов"));
    let (loud, after) = (peak(&base, 0.55, 0.95), peak(&base, 1.01, 2.0));
    test((loud - 0.4).abs() < 0.01 && after < 1e-4, format!("Плагин: громкость ноты {loud:.3}, после отпускания {after:.5}"));

    let mut p = song(1);
    p.tracks[0].ch[ch::TUNE] = 3.0;
    p.tracks[0].ch[ch::CENTS] = 50.0;
    let want = 440.0 * 2f32.powf(3.5 / 12.0);
    let c = cents_at(&play(&p)[24000 * 2..46000 * 2], want);
    test(c.is_some_and(|c| c.abs() < 6.0), format!("Плагин: сдвиг на 3,5 полутона, отклонение {c:?} центов"));

    let mut p = song(1);
    let id = p.tracks[0].id;
    let long = |key: u8, t: u32| Note { t, len: BAR - t, key, vel: 0.8, ..Note::default() };
    p.parts[0].notes.insert(id, vec![long(57, 0), long(64, BAR / 4), long(69, BAR / 2)]);
    let all = peak(&play(&p), 1.2, 1.9);
    p.tracks[0].ch[ch::VOICES] = 1.0;
    let mono = play(&p);
    let (solo, c) = (peak(&mono, 1.2, 1.9), cents_at(&mono[48000 * 2 + 9600..], 440.0));
    test(all > 0.9 && (solo - 0.4).abs() < 0.01 && c.is_some(), format!("Плагин: три ноты вместе {all:.2}, с одним голосом {solo:.2}"));
    p.tracks[0].ch[ch::VOICES] = 0.0;
    p.tracks[0].ch[ch::ARP] = 1.0;
    let v = play(&p);
    test(v.iter().all(|x| x.is_finite()) && peak(&v, 1.2, 1.9) > 0.2, "Плагин: арпеджио звучит".into());
    // Одна и та же клавиша внахлёст.
    p.tracks[0].ch[ch::ARP] = 0.0;
    p.parts[0].notes.insert(id, vec![long(69, 0), long(69, BAR / 8), long(69, BAR / 4)]);
    let v = play(&p);
    test((peak(&v, 1.0, 1.9) - 0.4).abs() < 0.01, format!("Плагин: повтор той же клавиши, громкость {:.2}", peak(&v, 1.0, 1.9)));

    // ---------- Задержка ----------
    let mut p = song(2);
    let twice = play(&p);
    test(diff(&twice, &base, 2.0) < 1e-3, format!("Плагин: две дорожки складываются, расхождение {:.5}", diff(&twice, &base, 2.0)));
    let f = fx(&mut p, None);
    p.tracks[1].fx.push(f);
    let r = rack(&p);
    let late = r.values().map(|x| x.late()).max().unwrap_or(0);
    let v = mix(&p, &r, SR);
    test(late == 960 && diff(&v, &twice, 1.0) < 1e-3, format!("Плагин: эффект задерживает на {late}, дорожки совпали с точностью {:.5}", diff(&v, &twice, 1.0)));
    let again = mix(&p, &r, SR);
    test(v == again, "Плагин: второй рендер такой же".into());
    drop(r);
    let mut q = song(1);
    q.tracks[0].ch[ch::SEND] = 1.0;
    q.ready();
    q.buses[0].vol = 0.894_427_2;
    q.buses[0].fx.clear();
    let dry = play(&q);
    let f = fx(&mut q, Some(0.5));
    q.buses[0].fx.push(f);
    let wet = play(&q);
    test(diff(&dry, &base, 2.0) < 1e-3 && diff(&wet, &dry, 1.0) < 1e-3, format!("Плагин на шине: прямой звук ждёт её, расхождение {:.5}", diff(&wet, &dry, 1.0)));
    let (a, b) = (fx(&mut q, Some(0.11)), fx(&mut q, Some(0.33)));
    q.tracks[0].fx.push(a);
    q.master_fx = vec![b];
    let v = play(&q);
    test(diff(&v, &dry, 1.0) < 1e-3, format!("Плагины на дорожке, шине и мастере вместе: расхождение {:.5}", diff(&v, &dry, 1.0)));
    // Группа с медленным плагином: остальные дорожки, посылы и шины её ждут.
    let mut w = song(3);
    w.tracks.iter_mut().for_each(|t| t.ch[ch::SEND] = 0.6);
    w.ready();
    w.buses[0].fx.clear();
    w.master_vol = 0.4;
    let still = play(&w);
    let (a, b, c) = (fx(&mut w, Some(0.41)), fx(&mut w, Some(0.17)), fx(&mut w, Some(0.23)));
    w.add_group("a", 1, &[0, 1]);
    w.add_group("b", 1, &[2]);
    w.groups[0].fx.push(a);
    w.groups[1].fx.push(b);
    w.tracks[1].fx.push(c);
    let v = play(&w);
    test(diff(&v, &still, 1.0) < 1e-3, format!("Плагины на двух группах и дорожке: расхождение {:.5}", diff(&v, &still, 1.0)));
    q.tracks[0].fx[0].on = false;
    let v = play(&q);
    test(diff(&v, &dry, 1.0) < 1e-3, format!("Выключенный плагин задержки не даёт: расхождение {:.5}", diff(&v, &dry, 1.0)));

    // Живой движок с неровными кусками звука.
    let live = |p: &Project, click: bool, secs: f32, act: &dyn Fn(&mut Engine, usize)| {
        let r = rack(p);
        let mut e = Engine::new(SR, snap(p, &r));
        e.cmd(Cmd::Metronome(click));
        let mut out: Vec<f32> = vec![];
        for i in 0.. {
            act(&mut e, i);
            let mut b = vec![0.0; [480, 441, 64, 1000][i % 4] * 2];
            e.process(&mut b, None);
            out.extend(b);
            if out.len() as f32 > secs * SR * 2.0 {
                break;
            }
        }
        out
    };
    // Замороженная дорожка с медленным плагином: стоит на том же месте, а сам плагин отдыхает.
    let mut w = song(2);
    w.parts[0].clips = vec![Clip { bar: 0, len: 2, off: 0 }];
    let f = fx(&mut w, Some(0.37));
    w.tracks[1].fx.push(f);
    let whole = |cold: bool| {
        let r = rack(&w);
        let mut x = snap(&w, &r);
        if cold {
            let b = crate::ice::bare(&w, 1);
            let v = bounce(snap(&b, &rack(&b)), SR, &AtomicBool::new(false)).unwrap_or_default();
            x = x.iced(vec![None, Some(Arc::new(crate::ice::Ice::new(b, SR, &v)))]);
        }
        let mut e = Engine::new(SR, x);
        e.cmd(Cmd::Play(Mode::Song, 0.0));
        let mut out = vec![0.0f32; SR as usize * 6];
        out.chunks_mut(1024).for_each(|c| e.process(c, None));
        out
    };
    let (a, b) = (whole(false), whole(true));
    test(diff(&a, &b, 1.0) < 1e-3 && peak(&a, 0.0, 2.9) > 0.1, format!("Замороженный плагин звучит на своём месте: расхождение {:.5}", diff(&a, &b, 1.0)));
    let part = q.parts[0].id;
    let start = |e: &mut Engine, i: usize| {
        if i == 0 {
            e.cmd(Cmd::Play(Mode::Part(part), 0.0));
        }
    };
    q.tracks[0].fx[0].on = true;
    let late: u32 = [0.11, 0.5, 0.33].iter().map(|x| (x * 4800.0f64).round() as u32).sum();
    let at = onset(&live(&q, false, 1.0, &start));
    test(at.abs_diff(24000 + late as usize + BLK) <= 1, format!("Живой звук: нота вышла на отсчёте {at}, задержка плагинов {late}"));
    let mut hush = q.clone();
    hush.parts[0].notes.clear();
    let at = onset(&live(&hush, true, 0.4, &start));
    test(at.abs_diff(late as usize + BLK) <= BLK, format!("Живой звук: щелчок метронома ждёт музыку, отсчёт {at}"));

    // Клавиша мышью и остановка на середине ноты.
    let one = song(1);
    let id = one.tracks[0].id;
    let v = live(&one, false, 1.0, &|e, i| match i {
        4 => e.cmd(Cmd::NoteOn(id, 69, 0.8)),
        40 => e.cmd(Cmd::NoteOff(id, 69)),
        _ => {}
    });
    let (on, off) = (peak(&v, 0.1, 0.3), peak(&v, 0.6, 1.0));
    test(on > 0.3 && off < 1e-4, format!("Живой звук: клавиша нажата {on:.2}, отпущена {off:.5}"));
    let part = one.parts[0].id;
    let v = live(&one, false, 1.5, &|e, i| match i {
        0 => e.cmd(Cmd::Play(Mode::Part(part), 0.0)),
        62 => e.cmd(Cmd::Stop),
        _ => {}
    });
    let (on, off) = (peak(&v, 0.51, 0.6), peak(&v, 0.8, 1.5));
    test(on > 0.3 && off < 1e-4, format!("Живой звук: стоп посреди ноты, было {on:.2}, стало {off:.5}"));
    let t = Instant::now();
    live(&q, false, 4.0, &start);
    let cpu = t.elapsed().as_secs_f32() / 4.0 * 100.0;
    test(cpu < 6.0, format!("Живой звук: четыре плагина занимают {cpu:.1}% одного ядра"));

    // ---------- Ручки ----------
    let mut p = song(1);
    let id = p.tracks[0].id;
    p.parts[0].notes.insert(id, vec![long(69, 0)]);
    p.parts[0].clips = vec![Clip { bar: 0, len: 1, ..Clip::default() }];
    p.autos = vec![AutoLane { target: Target::Plug(id, LEVEL), on: true, pts: vec![(0, 0.0), (BAR, 1.0)] }];
    let v = play(&p);
    let (a, b) = (peak(&v, 0.49, 0.51), peak(&v, 1.49, 1.51));
    test((a - 0.2).abs() < 0.01 && (b - 0.6).abs() < 0.01, format!("Автоматизация ручки плагина: на четверти {a:.3}, на трёх четвертях {b:.3}"));

    let x = Plug::open(&synth, SR, false).ok().unwrap();
    let open: Vec<_> = x.params().iter().filter(|p| p.open()).map(|p| p.name.clone()).collect();
    test(x.params().len() == 20 && open.len() == 18 && !open.iter().any(|n| n == "Peak" || n.starts_with("Break")), format!("Ручки плагина: всего {}, показываем {}", x.params().len(), open.len()));
    test(x.text(OCTAVE, 1.0) == "+1" && x.text(LEVEL, 0.5) == "50 %", format!("Ручки плагина словами: {}, {}", x.text(OCTAVE, 1.0), x.text(LEVEL, 0.5)));
    test(x.news().is_none(), "Нетронутый плагин не меняет проект".into());
    x.set(LEVEL, 0.25);
    let first = x.news();
    test(first.is_some() && x.news().is_none() && x.touched().is_some_and(|p| p.name == "Level"), "Повёрнутая ручка попадает в проект один раз".into());
    let mut v = synth.clone();
    v.state = first.clone().unwrap_or_default();
    let y = Plug::open(&v, SR, false).ok().unwrap();
    test((y.get(LEVEL) - 0.25).abs() < 1e-9, format!("Настройки плагина вернулись: {}", y.get(LEVEL)));
    let mut p = song(1);
    p.tracks[0].inst.vst = Some(Box::new(v.clone()));
    let json = serde_json::to_string(&p).unwrap_or_default();
    let back: Option<Project> = serde_json::from_str(&json).ok();
    let v = back.as_ref().map(play).unwrap_or_default();
    test(back.is_some_and(|b| b == p) && diff(&v, &base, 0.5) < 1e-3, format!("Проект с плагином из файла звучит так же, расхождение {:.5}", diff(&v, &base, 0.5)));
    y.load(&Blob::default());
    test((y.get(LEVEL) - 0.5).abs() < 1e-9 && y.news().is_none(), "Отмена возвращает плагину начальные настройки".into());
    let bad = json.replacen("\"state\":\"", "\"state\":\"!!", 1);
    let v = serde_json::from_str::<Project>(&bad).ok().map(|p| play(&p)).unwrap_or_default();
    test(diff(&v, &base, 1.0) < 1e-3, "Испорченные настройки плагина не мешают открыть проект".into());

    test(x.view().is_some(), "У плагина есть окно".into());
    // Показания звуковой половины доходят до окна.
    let tap = plug::Tap { at: 0, on: true, key: 69, vel: 0.8, cents: 0.0, id: 1 };
    let beat = plug::Beat { bpm: 120.0, count: 4, unit: 4, ..Default::default() };
    let (mut l, mut r) = ([0.0f32; BLK], [0.0f32; BLK]);
    let ran = x.run(&[tap], &mut l, &mut r, &beat);
    x.post();
    test(ran && (x.get(PEAK) - 0.2).abs() < 0.01, format!("Показания плагина: пик {:.3}", x.get(PEAK)));
    x.set(BREAK, 1.0);
    x.run(&[], &mut l, &mut r, &beat);
    test(l.iter().chain(&r).all(|x| *x == 0.0), "Испорченный звук плагина не идёт дальше".into());
    x.set(BREAK, 0.0);
    x.prepare(44100.0);
    x.run(&[tap], &mut l, &mut r, &plug::Beat { ..beat });
    test(l[0] > 0.1, "Плагин работает после смены частоты".into());

    let d = Plug::open(&delay, SR, false).ok().unwrap();
    d.set(GAIN, 0.5);
    d.set(AHEAD, 0.5);
    test(d.post() && d.late() == 2400 && !d.post(), format!("Плагин сменил задержку: {}", d.late()));
    test(d.view().is_none(), "Плагин без окна не роняет программу".into());
    d.load(&Blob::default());
    test(d.post() && d.late() == 960, format!("Отмена вернула плагину и задержку: {}", d.late()));
    // Автоматизация двигала ручку, а человек нет: проект от этого не меняется.
    d.news();
    d.turn(GAIN, 0.9);
    d.run(&[], &mut l, &mut r, &beat);
    test(d.news().is_none(), "Автоматизация не считается изменением проекта".into());

    // ---------- Поиск и сломанные плагины ----------
    plug::PATIENCE.store(4, Relaxed);
    let find = |old: &[plug::Found]| {
        let t = Instant::now();
        let mut s = plug::scan(std::slice::from_ref(&dir), old, false);
        let mut v = vec![];
        while s.done < s.total {
            let Ok(f) = s.rx.recv_timeout(std::time::Duration::from_secs(20)) else { break };
            s.done += 1;
            v.push(f);
        }
        (v, t.elapsed().as_secs_f32())
    };
    let (found, secs) = find(&[]);
    let mut got: BTreeMap<String, String> = BTreeMap::new();
    for f in &found {
        let name = Path::new(&f.path).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        got.insert(name, f.bad.clone().unwrap_or_else(|| format!("{} внутри", f.classes.len())));
    }
    for (name, want) in [("Taktonia Test", "2 внутри"), ("Crash", plug::CRASHED), ("Hang", plug::SLOW), ("Broken", plug::BROKEN), ("Old", plug::BITS)] {
        let g = got.get(name).map_or("не найден", |s| s);
        test(g == want, format!("Поиск плагинов, {name}: {g}"));
    }
    test(found.len() == 5 && secs < 15.0, format!("Поиск плагинов: {} файлов за {secs:.1} с", found.len()));
    let (again, secs) = find(&found);
    test(again.len() == 5 && secs < 0.5, format!("Повторный поиск берёт готовое: {secs:.2} с"));
    let gone = Vst { path: dir.join("Nothing.vst3").to_string_lossy().into(), ..synth.clone() };
    test(Plug::open(&gone, SR, false).err() == Some(plug::GONE), "Плагин, которого нет на компьютере".into());
    let mut p = song(2);
    p.tracks[0].inst.vst = Some(Box::new(gone));
    let v = play(&p);
    test(diff(&v, &base, 1.0) < 1e-3, "Трек без одного плагина играет остальными дорожками".into());

    // Список работающих плагинов: пока программа жива, его не видно, после падения он остаётся.
    let home = std::env::temp_dir().join(format!("taktonia-check-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&home);
    let mut use_ = plug::InUse::default();
    use_.write(&home, &[(&synth.path, &synth.cid), (&delay.path, &delay.cid)]);
    let alive = plug::InUse::suspects(&home).len();
    use_.write(&home, &[(&synth.path, &synth.cid)]);
    drop(use_);
    let left = plug::InUse::suspects(&home);
    let again = plug::InUse::suspects(&home).len();
    let mut use_ = plug::InUse::default();
    use_.write(&home, &[(&synth.path, &synth.cid)]);
    use_.clear();
    let clean = std::fs::read_dir(&home).map_or(9, |d| d.count());
    let _ = std::fs::remove_dir(&home);
    test(alive == 0 && left == [(synth.path.clone(), synth.cid.clone())] && again == 0 && clean == 0, format!("После падения известно, какой плагин был открыт: {alive} {} {again} {clean}", left.len()));

    // ---------- Порядок внутри ----------
    drop((x, y, d));
    plug::bury();
    let (faults, alive) = inside();
    test(faults.is_empty(), format!("Плагин доволен обращением: {}", if faults.is_empty() { "нарушений нет" } else { &faults }));
    test(alive == 0, format!("Закрытые плагины не остаются в памяти: живых объектов {alive}"));
}
