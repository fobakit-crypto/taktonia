//! Заморозка: звук дорожки посчитан заранее и играет готовым, процессор свободен.
//! Фейдер, панорама, посылы, ширина и сайдчейн остаются живыми.
use std::sync::Arc;

use crate::groups::FLAT;
use crate::model::*;
use crate::params::*;

/// Запись хранится кусками, тихие куски места не занимают.
const SPAN: usize = 4096;

pub struct Ice {
    /// Из чего посчитан звук. Пока дорожка в проекте такая же, запись годится.
    pub bare: Project,
    pub sr: f32,
    gain: f32,
    spans: Vec<Box<[[i16; 2]]>>,
}

impl Ice {
    pub fn new(bare: Project, sr: f32, v: &[f32]) -> Self {
        let top = v.iter().fold(0.0f32, |m, x| m.max(x.abs())).min(1e6);
        let k = if top > 0.0 { 32767.0 / top } else { 0.0 };
        let pack = |c: &[f32]| {
            if c.iter().all(|x| (x * k).abs() < 0.5) {
                return Box::default();
            }
            c.chunks_exact(2).map(|f| [0, 1].map(|i| (f[i] * k).round() as i16)).collect()
        };
        Self { bare, sr, gain: top / 32767.0, spans: v.chunks(SPAN * 2).map(pack).collect() }
    }

    fn at(&self, i: i64) -> [f32; 2] {
        let i = usize::try_from(i).unwrap_or(usize::MAX);
        self.spans.get(i / SPAN).and_then(|s| s.get(i % SPAN)).map_or([0.0; 2], |f| f.map(|x| x as f32 * self.gain))
    }

    pub fn bytes(&self) -> usize {
        self.spans.iter().map(|s| s.len() * 4).sum()
    }
}

impl Track {
    /// Закрытый хэт это барабан 3, открытый 4.
    pub fn hat(&self, kind: f32) -> bool {
        self.inst.kind == InstKind::Drum && self.inst.p.first().is_some_and(|k| k.round() == kind)
    }
}

/// Настройки канала, которые действуют уже после эффектов и поэтому не замораживаются.
fn after(k: usize) -> bool {
    matches!(k, ch::WIDTH | ch::PHASE | ch::DUCK | ch::DUCK_BACK) || (ch::SEND..ch::SEND + BUSES).contains(&k)
}

/// Проект, в котором осталась одна дорожка и только то, что влияет на её звук до фейдера.
pub fn bare(p: &Project, i: usize) -> Project {
    let strip = |t: &Track, vol: f32| {
        let ch = CHANNEL.iter().enumerate().map(|(k, d)| if after(k) { d.def } else { t.ch.get(k).copied().unwrap_or(d.def) }).collect();
        Track { name: String::new(), color: 0, vol, pan: 0.0, mute: false, solo: false, duck: 0, group: 0, frozen: false, takes: vec![], ch, ..t.clone() }
    };
    let t = &p.tracks[i];
    let mut tracks = vec![strip(t, FLAT)];
    if t.hat(4.0) {
        // Открытый хэт глушат закрытые: они играют рядом беззвучно.
        let solo = p.any_solo();
        tracks.extend(p.tracks.iter().filter(|x| x.hat(3.0) && p.heard(x, solo)).map(|x| Track { fx: vec![], ..strip(x, 0.0) }));
    }
    let own = |id: u32| tracks.iter().any(|t| t.id == id);
    let uses = |x: &&Part| !x.mute && !x.clips.is_empty() && x.notes.get(&t.id).is_some_and(|v| !v.is_empty());
    let part = |x: &Part| Part {
        id: x.id,
        name: String::new(),
        color: 0,
        bars: x.bars,
        mute: false,
        notes: x.notes.iter().filter(|n| own(*n.0) && !n.1.is_empty()).map(|(k, v)| (*k, v.clone())).collect(),
        clips: x.clips.clone(),
    };
    let fx = |uid: u32| t.fx.iter().any(|f| f.uid == uid);
    let line = |a: &&AutoLane| {
        a.on && !a.pts.is_empty()
            && match a.target {
                Target::Inst(id, _) => own(id),
                Target::Chan(id, k) => own(id) && !after(k),
                Target::Fx(uid, _) => fx(uid),
                Target::Plug(id, _) => id == t.id || fx(id),
                Target::Tempo => true,
                _ => false,
            }
    };
    // Лад слышен только автотюну.
    let tuned = t.fx.iter().any(|f| f.kind == FxKind::Tune);
    Project {
        name: String::new(),
        bpm: p.bpm,
        meter: p.meter,
        swing: p.swing,
        root: if tuned { p.root } else { 0 },
        scale: if tuned { p.scale } else { 0 },
        parts: p.parts.iter().filter(uses).map(part).collect(),
        autos: p.autos.iter().filter(line).cloned().collect(),
        tracks,
        ..Project::default()
    }
}

/// Место в готовой записи, которое сейчас звучит.
struct Head {
    ice: Arc<Ice>,
    at: i64,
    g: f32,
    /// На сколько громкость меняется за отсчёт.
    d: f32,
}

impl Head {
    fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (x, y) in l.iter_mut().zip(r) {
            let f = self.ice.at(self.at);
            *x += f[0] * self.g;
            *y += f[1] * self.g;
            self.g = (self.g + self.d).clamp(0.0, 1.0);
            self.at += 1;
        }
    }

    fn over(&self) -> bool {
        self.g <= 0.0 && self.d <= 0.0 || self.at >= (self.ice.spans.len() * SPAN) as i64
    }
}

/// Проигрывает запись по месту в треке. Прошлые места дозвучивают сами: после круга хвост не обрывается.
#[derive(Default)]
pub struct Drip {
    main: Option<Head>,
    rest: [Option<Head>; 3],
    /// Круг вернулся к началу: новое место начинается быстро, чтобы первый удар не смазался.
    sharp: Option<f32>,
}

impl Drip {
    /// Текущее место уходит: дозвучивает как есть или затихает со скоростью `fade`.
    pub fn leave(&mut self, fade: Option<f32>) {
        let Some(mut h) = self.main.take() else { return };
        h.d = fade.map_or(h.d, |s| -s);
        let slot = self.rest.iter().position(Option::is_none).unwrap_or_else(|| {
            let level = |k: &usize| self.rest[*k].as_ref().map_or(0.0, |h| h.g);
            (0..self.rest.len()).min_by(|a, b| level(a).total_cmp(&level(b))).unwrap_or(0)
        });
        self.rest[slot] = Some(h);
    }

    /// Кусок пошёл на новый круг. То, что в треке дальше, звучать не должно.
    pub fn turn(&mut self, step: f32) {
        self.leave(Some(step));
        self.sharp = Some(step);
    }

    /// Всё быстро затихает.
    pub fn hush(&mut self, step: f32) {
        self.leave(Some(step));
        self.rest.iter_mut().flatten().for_each(|h| h.d = -step);
    }

    /// Прибавляет звук записи `ice` с отсчёта `at`. Возвращает, есть ли что слушать.
    pub fn run(&mut self, ice: Option<&Arc<Ice>>, at: i64, step: f32, l: &mut [f32], r: &mut [f32]) -> bool {
        let same = |h: &Head| ice.is_some_and(|i| Arc::ptr_eq(i, &h.ice)) && (h.at - at).abs() <= 2;
        if !self.main.as_ref().is_some_and(same) {
            self.leave(Some(step));
            let d = self.sharp.unwrap_or(step);
            self.main = ice.map(|i| Head { ice: i.clone(), at, g: if at <= 0 { 1.0 } else { 0.0 }, d });
        }
        self.sharp = None;
        let mut busy = false;
        for h in self.rest.iter_mut().filter(|h| h.is_some()) {
            if let Some(x) = h {
                x.run(l, r);
                busy = true;
                if x.over() {
                    *h = None;
                }
            }
        }
        if let Some(h) = &mut self.main {
            busy |= !h.over();
            h.run(l, r);
        }
        busy
    }
}

/// Проверка для `--check`: замороженная дорожка звучит так же, как живая.
pub fn tests() -> Vec<(bool, String)> {
    use crate::engine::*;
    use std::sync::atomic::{AtomicBool, AtomicU32};
    const SR: f32 = 48000.0;
    let mut out = vec![];
    let snap = |p: &Project| Snapshot::new(p.clone(), Arc::new(Bank::new()), Arc::default());
    let ice = |p: &Project, i: usize| {
        let b = bare(p, i);
        let v = bounce(snap(&b), SR, &AtomicBool::new(false)).unwrap_or_default();
        Arc::new(Ice::new(b, SR, &v))
    };
    let iced = |p: &Project, list: &[usize]| snap(p).iced((0..p.tracks.len()).map(|i| list.contains(&i).then(|| ice(p, i))).collect());
    // Живой движок. `act` вызывается перед каждым куском звука, их около ста в секунду.
    let live = |s: Snapshot, secs: f32, act: &mut dyn FnMut(&mut Engine, usize)| {
        let mut e = Engine::new(SR, s);
        let mut v = vec![0.0f32; (SR * secs) as usize * 2];
        for (i, c) in v.chunks_mut(1024).enumerate() {
            act(&mut e, i);
            e.process(c, None);
        }
        v
    };
    let level = |v: &[f32]| v.chunks(9600).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).collect::<Vec<f32>>();
    let start = |e: &mut Engine, i: usize| {
        if i == 0 {
            e.cmd(Cmd::Play(Mode::Song, 0.0));
        }
    };
    let diff = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    let peak = |v: &[f32]| v.iter().fold(0.0f32, |m, x| m.max(x.abs()));

    // Бас с хорусом и эхом, приседает под бочку, стоит в группе, крутит свои ручки и посылает звук на шину.
    let song = || {
        let mut p = Project { bpm: 120.0, master_vol: 0.4, ..Default::default() };
        p.ready();
        let x = p.add_part("p", 1);
        p.parts[x].clips.push(Clip { bar: 0, len: 2, off: 0 });
        for (k, kind) in [InstKind::Wave, InstKind::Drum, InstKind::Sub].into_iter().enumerate() {
            let mut inst = Instrument::new(kind);
            if kind == InstKind::Drum {
                inst.p[5] = 2.0;
            }
            let i = p.add_track("t", inst);
            let id = p.tracks[i].id;
            let notes = (0..4).map(|q| Note { t: q * PPQ, len: if k == 1 { STEP } else { PPQ + STEP }, key: [57, 60, 36][k] + q as u8, vel: 0.8, ..Note::default() });
            p.parts[x].notes.insert(id, notes.collect());
        }
        let (a, b) = (p.make_fx(FxKind::Chorus), p.make_fx(FxKind::Echo));
        p.tracks[0].fx = vec![a, b];
        (p.tracks[0].pan, p.tracks[0].duck, p.tracks[0].vol) = (-0.4, p.tracks[1].id, 0.6);
        (p.tracks[0].ch[ch::SEND], p.tracks[0].ch[ch::WIDTH], p.tracks[0].ch[ch::DUCK]) = (0.5, 1.4, 0.8);
        let (id, uid) = (p.tracks[0].id, p.tracks[0].fx[1].uid);
        for t in [Target::TrackVol(id), Target::Inst(id, 3), Target::Fx(uid, 1), Target::Chan(id, ch::SEND)] {
            p.autos.push(AutoLane { target: t, on: true, pts: vec![(0, 0.3), (BAR * 2, 0.7)] });
        }
        p.add_group("g", 1, &[0, 2]);
        p.groups[0].vol = 0.7;
        p
    };
    let p = song();
    let warm = live(snap(&p), 9.0, &mut |e, i| start(e, i));
    let cold = live(iced(&p, &[0, 2]), 9.0, &mut |e, i| start(e, i));
    let round = SR as usize * 8;
    let d = diff(&warm[..round], &cold[..round]);
    out.push((d < 2e-4 && peak(&warm) > 0.05, format!("Замороженные дорожки звучат как живые: расхождение {d:.6} при пике {:.2}", peak(&warm))));
    // На втором круге хорус живого звука уже в другой фазе, поэтому сравниваем громкость. Эхо конца слышно и в начале.
    let far = level(&warm[round..]).iter().zip(level(&cold[round..])).map(|(a, b)| (a / b.max(1e-5)).ln().abs()).fold(0.0, f32::max);
    out.push((far < 0.35, format!("Второй круг: хвост первого не обрывается, громкость разошлась не больше чем в {:.2} раза", far.exp())));

    // Замороженная дорожка не занимает голоса.
    let sh = Shared::new();
    let mut e = Engine::new(SR, iced(&p, &[0, 1, 2]));
    e.cmd(Cmd::Play(Mode::Song, 0.0));
    let mut most = 0;
    let mut b = [0.0f32; 960];
    for _ in 0..200 {
        e.process(&mut b, Some(&sh));
        most = most.max(sh.voices.load(std::sync::atomic::Ordering::Relaxed));
    }
    out.push((most == 0, format!("Замороженные дорожки не тратят голоса: {most}")));

    // Старт с середины звучит так, будто трек играл с начала.
    let mid = live(iced(&p, &[0]), 1.5, &mut |e, i| if i == 0 { e.cmd(Cmd::Play(Mode::Song, PPQ as f64 * 2.5)) });
    let mut alone = p.clone();
    (alone.tracks[1].mute, alone.tracks[2].mute) = (true, true);
    alone.buses.clear();
    let from = (1.25 * SR) as usize * 2;
    let whole = live(iced(&alone, &[0]), 3.0, &mut |e, i| start(e, i));
    let part = live(iced(&alone, &[0]), 1.5, &mut |e, i| if i == 0 { e.cmd(Cmd::Play(Mode::Song, PPQ as f64 * 2.5)) });
    let n = (0.1 * SR) as usize * 2;
    let d = diff(&whole[from + n..from + part.len()], &part[n..]);
    out.push((d < 2e-3 && peak(&mid) > 0.05, format!("Старт с середины: расхождение {d:.6}")));

    // Заморозка и разморозка на ходу: ни щелчка, ни провала.
    let (on, off) = (iced(&p, &[0]), snap(&p));
    let v = live(off.clone(), 4.0, &mut |e, i| {
        start(e, i);
        if i == 100 {
            e.load(on.clone());
        }
        if i == 260 {
            e.load(off.clone());
        }
    });
    let at = |s: f32| (s * SR) as usize * 2;
    let jump = |v: &[f32]| v.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max);
    let (a, b) = (diff(&v[at(1.1)..at(2.5)], &warm[at(1.1)..at(2.5)]), jump(&v) / jump(&warm));
    out.push((a < 2e-3 && b < 1.3, format!("Заморозка на ходу: расхождение {a:.6}, скачки как обычно {b:.2}")));

    // Клавиши на замороженной дорожке звучат поверх неё, а стоп гасит всё.
    let v = live(iced(&p, &[0]), 3.0, &mut |e, i| {
        start(e, i);
        if i == 50 {
            e.cmd(Cmd::NoteOn(p.tracks[0].id, 72, 0.9));
        }
        if i == 90 {
            e.cmd(Cmd::NoteOff(p.tracks[0].id, 72));
        }
    });
    let hand = diff(&v[at(0.5)..at(0.8)], &cold[at(0.5)..at(0.8)]);
    let mut dry = alone.clone();
    dry.tracks[0].fx.clear();
    dry.autos.clear();
    let v = live(iced(&dry, &[0]), 2.0, &mut |e, i| {
        start(e, i);
        if i == 100 {
            e.cmd(Cmd::Stop);
        }
    });
    let left = peak(&v[at(1.2)..]);
    out.push((hand > 0.004 && left < 1e-5, format!("Клавиши поверх замороженной дорожки слышны ({hand:.2}), после остановки тихо ({left:.6})")));

    // Что портит запись, а что нет.
    let b = bare(&p, 0);
    let same = |f: &dyn Fn(&mut Project)| {
        let mut q = p.clone();
        f(&mut q);
        bare(&q, 0) == b
    };
    let id = p.tracks[0].id;
    let keep = same(&|q| (q.tracks[0].vol, q.tracks[0].pan, q.tracks[0].mute, q.tracks[0].ch[ch::SEND]) = (0.1, 0.9, true, 0.0))
        && same(&|q| q.tracks[2].inst.p[0] = 0.0)
        && same(&|q| q.groups.clear())
        && same(&|q| (q.root, q.scale, q.master_vol) = (3, 1, 0.2));
    let spoil = [
        same(&|q| q.parts[0].notes.get_mut(&id).into_iter().flatten().for_each(|n| n.key += 1)),
        same(&|q| q.tracks[0].fx[0].p[0] += 0.1),
        same(&|q| q.tracks[0].inst.p[1] += 0.1),
        same(&|q| q.bpm = 121.0),
        same(&|q| q.parts[0].clips[0].len = 1),
        same(&|q| q.swing = 0.4),
    ];
    out.push((keep && !spoil.contains(&true), format!("Запись устаревает только от того, что меняет звук: {spoil:?}")));

    // Хэты: файл звучит как живой трек, заморозка этого не меняет.
    let mut h = Project { bpm: 120.0, master_vol: 0.6, ..Default::default() };
    let x = h.add_part("p", 1);
    h.parts[x].clips.push(Clip { bar: 0, len: 1, off: 0 });
    for (kind, t) in [(4.0, 0), (3.0, STEP * 2)] {
        let mut inst = Instrument::new(InstKind::Drum);
        (inst.p[0], inst.p[5], inst.p[2]) = (kind, 2.0, inst.p[2].max(0.5));
        let i = h.add_track("h", inst);
        let id = h.tracks[i].id;
        h.parts[x].notes.insert(id, vec![Note { t, len: STEP, key: 60, vel: 1.0, ..Note::default() }, Note { t: t + PPQ * 2, len: STEP, key: 60, vel: 1.0, ..Note::default() }]);
    }
    let warm = live(snap(&h), 1.9, &mut |e, i| start(e, i));
    let file = render(snap(&h), SR, &AtomicU32::new(0), &AtomicBool::new(false)).unwrap_or_default();
    let n = file.len().min(warm.len() - BLK * 2);
    let d = [diff(&file[..n], &warm[BLK * 2..]), diff(&warm, &live(iced(&h, &[0]), 1.9, &mut |e, i| start(e, i))), diff(&warm, &live(iced(&h, &[1]), 1.9, &mut |e, i| start(e, i)))];
    let mut free = h.clone();
    free.tracks[1].mute = true;
    let rings = diff(&live(snap(&free), 1.9, &mut |e, i| start(e, i))[at(0.3)..at(0.45)], &warm[at(0.3)..at(0.45)]);
    out.push((d.iter().all(|x| *x < 1e-3) && rings > 1e-3, format!("Закрытый хэт глушит открытый в файле и в заморозке: расхождения {d:.5?}, без него хвост {rings:.3}")));

    let mut q = p.clone();
    q.tracks[0].frozen = true;
    let json = serde_json::to_string(&q).unwrap_or_default();
    let back: Project = serde_json::from_str(&json).unwrap_or_default();
    let plain = serde_json::to_string(&p).unwrap_or_default();
    out.push((back == q && !plain.contains("frozen"), "Заморозка сохраняется в проекте".into()));
    let rec = ice(&p, 0);
    let quiet = Ice::new(Project::default(), SR, &vec![0.0; SR as usize * 2]);
    out.push((rec.bytes() > 0 && quiet.bytes() == 0, format!("Тишина не занимает память: {} КБ на четыре секунды звука", rec.bytes() / 1024)));
    out
}