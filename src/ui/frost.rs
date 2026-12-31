//! Заморозка дорожек: считает их звук в фоне и следит, чтобы он не устарел.
use std::sync::mpsc::TryRecvError;

use super::*;
use crate::ice::{Ice, bare};
use crate::plug::{Plug, Rack};

pub struct Frost {
    done: Vec<Arc<Ice>>,
    /// Что ещё надо посчитать.
    want: Vec<Project>,
    job: Option<Work>,
    /// Что посчитать не удалось: второй раз не пробуем.
    lost: Vec<Project>,
    /// Когда проект последний раз менялся.
    calm: Instant,
    /// С какого времени процессор не успевает.
    pub hot: Option<Instant>,
}

struct Work {
    bare: Project,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Option<Ice>>,
}

impl Default for Frost {
    fn default() -> Self {
        Self { done: vec![], want: vec![], job: None, lost: vec![], calm: Instant::now(), hot: None }
    }
}

impl App {
    /// Даёт снимку готовый звук замороженных дорожек и запоминает, какого ещё не хватает.
    pub fn frost(&mut self, s: Snapshot) -> Snapshot {
        let sr = self.out.as_ref().map(|o| o.sr);
        self.frost.want.clear();
        self.frost.calm = Instant::now();
        let list = s.project.tracks.iter().enumerate().map(|(i, t)| {
            let sr = sr.filter(|_| t.frozen)?;
            let b = bare(&s.project, i);
            let found = self.frost.done.iter().find(|x| x.sr == sr && x.bare == b).cloned();
            if found.is_none() && !self.frost.lost.contains(&b) {
                self.frost.want.push(b);
            }
            found
        });
        let list: Vec<_> = list.collect();
        // Дорожку успели изменить: прежний расчёт уже не нужен.
        if self.frost.job.as_ref().is_some_and(|w| !self.frost.want.contains(&w.bare)) {
            self.stop_frost();
        }
        // Старый звук отпускаем, только когда его больше не держит звуковой поток.
        self.frost.done.retain(|x| Arc::strong_count(x) > 1 || list.iter().flatten().any(|y| Arc::ptr_eq(x, y)));
        s.iced(list)
    }

    /// Идёт ли расчёт: пока он идёт, окно обновляется чаще.
    pub fn freezing(&self) -> bool {
        self.frost.job.is_some() || !self.frost.want.is_empty()
    }

    fn stop_frost(&mut self) {
        if let Some(w) = self.frost.job.take() {
            w.cancel.store(true, Relaxed);
        }
    }

    /// Каждый кадр: забирает готовое и берётся за следующую дорожку, когда человек перестал её менять.
    pub fn freeze_frame(&mut self) {
        if let Some(w) = &self.frost.job {
            match w.rx.try_recv() {
                Ok(Some(x)) => {
                    self.frost.done.push(Arc::new(x));
                    self.frost.job = None;
                    self.sent = None;
                }
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    self.frost.lost.push(w.bare.clone());
                    self.frost.want.retain(|b| *b != w.bare);
                    self.frost.job = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let load = f32::from_bits(self.shared.load.load(Relaxed));
        if load > 0.7 {
            self.frost.hot = self.frost.hot.or(Some(Instant::now()));
        } else if load < 0.4 && self.frost.hot.is_some_and(|t| t.elapsed() > Duration::from_secs(20)) {
            self.frost.hot = None;
        }
        if self.frost.job.is_some() || self.job.is_some() || self.mic.is_some() || self.frost.calm.elapsed() < Duration::from_millis(1000) {
            return;
        }
        let (Some(b), Some(sr)) = (self.frost.want.first().cloned(), self.out.as_ref().map(|o| o.sr)) else { return };
        // У расчёта свои копии плагинов: живой звук им не мешает.
        let rack: Rack = b.plugs().filter_map(|(id, v)| Some((id, Plug::open(v, 44100.0, true).ok()?))).collect();
        let (tx, rx) = channel();
        let (cancel, bank) = (Arc::new(AtomicBool::new(false)), self.bank.clone());
        let (p, stop) = (b.clone(), cancel.clone());
        std::thread::spawn(move || {
            let s = Snapshot::whole(p.clone(), bank).with(&rack);
            drop(rack);
            let _ = tx.send(bounce(s, sr, &stop).map(|v| Ice::new(p, sr, &v)));
        });
        self.frost.job = Some(Work { bare: b, cancel, rx });
    }

    /// Готов ли звук замороженной дорожки.
    fn solid(&self, id: u32) -> bool {
        !self.frost.want.iter().any(|b| b.tracks[0].id == id)
    }

    pub fn freeze(&mut self, i: usize, on: bool) {
        let name = tr(&self.p.tracks[i].name).to_string();
        self.p.tracks[i].frozen = on;
        self.note(if on { t!("Frozen: {}. It sounds the same but hardly loads the processor. You can still edit it", name) } else { t!("Unfrozen: {}", name) }, false);
    }

    /// Дорожки, которые есть смысл заморозить: играют в треке и считаются на ходу.
    fn heavy(&self) -> Vec<usize> {
        let plays = |t: &Track| !t.cuts.is_empty() || self.p.parts.iter().any(|x| !x.clips.is_empty() && x.notes.get(&t.id).is_some_and(|v| !v.is_empty()));
        (0..self.p.tracks.len()).filter(|i| Some(&self.p.tracks[*i]).is_some_and(|t| !t.frozen && t.inst.kind != InstKind::Drum && plays(t))).collect()
    }

    /// Кнопка внизу, когда процессор не успевает.
    pub fn cool_button(&mut self, ui: &mut Ui) {
        if !self.frost.hot.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) || !self.song_mode {
            return;
        }
        let list = self.heavy();
        if list.is_empty() {
            return;
        }
        let name = "Freeze the tracks";
        let r = btn_h(ui, &self.th(), tr(name), name, Look::Key, 22.0);
        hint(&r, "The processor is struggling. Frozen tracks sound the same but hardly load it. You can still edit them");
        if r.clicked() {
            for i in &list {
                self.p.tracks[*i].frozen = true;
            }
            self.frost.hot = None;
            self.note(t!("Tracks frozen: {}", list.len()), false);
        }
    }

    /// Снежинка у замороженной дорожки. Бледная, пока звук ещё считается.
    pub fn snow(&self, p: &Painter, i: usize, at: Pos2) -> bool {
        let t = &self.p.tracks[i];
        if t.frozen {
            let th = self.th();
            icon(p, Icon::Snow, at, if self.solid(t.id) { th.text } else { th.mute });
        }
        t.frozen
    }

    /// Для самопроверки: что заморожено и готово ли.
    pub fn frost_log(&self) -> String {
        let v: Vec<String> = self.p.tracks.iter().filter(|t| t.frozen).map(|t| format!("{} {}", t.name, if self.solid(t.id) { "готова" } else { "ждёт" })).collect();
        format!("[{}], записей {}, память {} КБ, голосов {}", v.join(", "), self.frost.done.len(), self.frost.done.iter().map(|x| x.bytes()).sum::<usize>() / 1024, self.shared.voices.load(Relaxed))
    }
}