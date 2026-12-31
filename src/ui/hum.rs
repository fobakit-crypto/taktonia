//! «Напеть»: голос с микрофона или готовая запись превращаются в ноты.
use super::takes::Rec;
use super::*;
use crate::hum::{self, Fit, Placed};
use crate::tape::Cut;
use crate::voice::Sample;

/// Сколько секунд до сильной доли тоже слушаем: первую ноту часто берут чуть раньше.
pub const EARLY: f64 = 0.2;

impl App {
    /// Кнопка «Напеть мелодию»: под отсчёт и щелчки записывает голос, а по «Стоп» пишет ноты.
    pub fn hum_button(&mut self, ui: &mut Ui) {
        let th = self.th();
        let on_ = self.mic.as_ref().is_some_and(|r| r.hum);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let r = btn(ui, &th, if on_ { "Finish humming" } else { "Hum a melody" }, if on_ { Look::Lamp(true) } else { Look::Key });
            hint(&r, "Hum or whistle to the clicks, and Taktonia writes the notes for the selected instrument");
            if r.clicked() {
                self.toggle_hum();
            }
            match &self.mic {
                Some(rec) if on_ => super::mic::level(ui, &th, rec.mic.level(), 56.0),
                Some(_) => {}
                None => {
                    let r = icon_btn(ui, &th, Icon::Set, CTL, false, "Microphone, count before recording and matching the voice to the music");
                    Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.mic_menu(ui));
                }
            }
        });
    }

    pub fn toggle_hum(&mut self) {
        if self.mic.is_some() {
            return self.stop();
        }
        if self.playing() {
            self.stop();
        }
        match Mic::start(self.set.mic.as_deref()) {
            Ok(mic) => {
                self.set.last_mic = Some(mic.name.clone());
                self.aim();
                self.set_song_mode(false);
                self.mic = Some(Rec { mic, t: 0, lead: 0.0, into: None, hum: true });
                // Музыка на это время замолкает: иначе микрофон услышит и её.
                self.sent = None;
                self.send(Cmd::Metronome(true));
                self.count_from(0.0);
                self.rec_lead();
            }
            Err(e) => self.note(t!("{}. Check the microphone and its permission in Windows settings", e), true),
        }
    }

    /// Барабанам мелодия не нужна: выбираем инструмент, который играет по нотам, или добавляем рояль.
    fn aim(&mut self) {
        let tonal = |t: &Track| crate::chords::tonal(t);
        if self.p.tracks.get(self.sel).is_some_and(tonal) {
            return;
        }
        let i = self.p.tracks.iter().rposition(tonal).unwrap_or_else(|| self.p.add_track("Piano", styles::preset(InstKind::Real, "Concert grand")));
        self.pick_track(i);
    }

    /// Голос записан: пишет ноты в открытый паттерн, а если место занято, то в новый. `lead` это сколько секунд записано до сильной доли.
    pub fn keep_hum(&mut self, s: &Sample, lead: f64) {
        // Пока человек пел, он мог выбрать барабан.
        self.aim();
        let v: Vec<f32> = s.l.iter().zip(&s.r).map(|(a, b)| (a + b) * 0.5).collect();
        let list = hum::sung(&v, s.sr);
        let per_sec = self.p.bpm as f64 / 60.0 * PPQ as f64;
        let list: Vec<Placed> = list.iter().map(|n| n.place(|x| (x - lead) * per_sec, 0.0)).collect();
        let mut notes = self.fit_sung(&list);
        // Пока человек собирался с духом, прошли пустые такты: мелодия начинается без них.
        let long = self.p.bar();
        let idle = notes.first().map_or(0, |n| n.t / long * long);
        notes.iter_mut().for_each(|n| n.t -= idle);
        let Some(bars) = need(&mut notes, long) else {
            return self.note(tr("No melody heard. Hum louder or closer to the microphone, one note at a time"), true);
        };
        let id = self.p.tracks[self.sel].id;
        let free = self.p.parts[self.part].notes.get(&id).is_none_or(Vec::is_empty);
        if free {
            if bars > self.p.parts[self.part].bars {
                self.set_bars(bars);
            }
        } else {
            let i = self.p.add_part("Hummed", bars);
            self.pick_part(i);
        }
        let n = notes.len();
        let i = self.part;
        self.p.parts[i].notes.insert(id, notes);
        self.show_notes();
        self.note(if free { t!("Done, notes: {}. Press Space to listen", n) } else { t!("Done, notes: {}. They are in a new pattern. Press Space to listen", n) }, false);
    }

    fn show_notes(&mut self) {
        self.roll.selected.clear();
        self.roll.whole();
        self.roll.center = true;
        self.open_tab(Tab::Notes);
    }

    fn fit_sung(&self, list: &[Placed]) -> Vec<Note> {
        let home = self.p.tracks.get(self.sel).map_or(60, |t| t.inst.home_key());
        // Точнее шестнадцатой голосом не поют.
        hum::write(list, &self.p, &Fit { grid: self.roll.grid.max(STEP), home, lock: self.roll.in_scale })
    }

    /// Запись на дорожке становится нотами: новый инструмент и паттерн на том же месте трека.
    pub fn voice_to_notes(&mut self, i: usize) {
        let Some(s) = self.sample(i) else {
            return self.note(tr("The sound file is missing. Choose it again on the Sound tab"), true);
        };
        let clock = Clock::new(&self.p);
        // Если выделены куски этой дорожки, берём только их.
        let picked: Vec<Cut> = self.chosen_cuts().into_iter().filter(|c| c.0 == i).map(|c| c.1).collect();
        let cuts = if picked.is_empty() { self.p.tracks[i].cuts.clone() } else { picked };
        let mut list: Vec<Placed> = vec![];
        for c in cuts.iter().filter(|c| !c.mute) {
            let at = |x: f64| ((x * s.sr as f64) as usize).min(s.l.len());
            let (a, b) = (at(c.from), at(c.from + c.secs));
            let v: Vec<f32> = s.l[a..b].iter().zip(&s.r[a..b]).map(|(a, b)| (a + b) * 0.5).collect();
            list.extend(hum::sung(&v, s.sr).iter().map(|n| n.place(|x| c.tick(c.from + x, &clock), c.pitch)));
        }
        list.sort_by(|a, b| a.t.total_cmp(&b.t));
        let name = tr(&self.p.tracks[i].name).to_string();
        let was = (self.p.clone(), self.sel);
        let k = self.p.add_track(&t!("{}, notes", name), styles::preset(InstKind::Real, "Concert grand"));
        self.pick_track(k);
        let mut notes = self.fit_sung(&list);
        let long = self.p.bar();
        let first = notes.first().map_or(0, |n| n.t / long);
        notes.iter_mut().for_each(|n| n.t -= first * long);
        let n = notes.len();
        let id = self.p.tracks[k].id;
        // Голос на всю песню длиннее самого длинного паттерна: тогда паттернов несколько, один за другим.
        let span = MAX_BARS * long;
        let mut open = None;
        for i in 0..notes.last().map_or(0, |n| n.t / span + 1) {
            let mut some: Vec<Note> = notes.iter().filter(|n| n.t / span == i).map(|n| Note { t: n.t - i * span, ..n.clone() }).collect();
            let Some(bars) = need(&mut some, long) else { continue };
            let part = self.p.add_part(&name, bars);
            self.p.parts[part].notes.insert(id, some);
            self.p.parts[part].clips.push(Clip { bar: first + i * MAX_BARS, len: bars, off: 0 });
            open = open.or(Some(part));
        }
        let Some(part) = open else {
            self.p = was.0;
            self.pick_track(was.1);
            return self.note(tr("No melody heard in this sound. It works with one voice or one instrument without chords"), true);
        };
        self.pick_part(part);
        self.show_notes();
        self.note(t!("Done, notes: {}. The piano plays them in the same place of the track", n), false);
    }
}

/// Сколько тактов нужно нотам: один, два, четыре, дальше по четыре. То, что не влезает в самый длинный паттерн, отрезается.
fn need(notes: &mut Vec<Note>, long: u32) -> Option<u32> {
    let last = notes.iter().map(|n| n.t + n.len).max()?;
    let bars = match last.div_ceil(long) {
        0 | 1 => 1,
        2 => 2,
        n => n.div_ceil(4) * 4,
    }
    .min(MAX_BARS);
    let end = bars * long;
    notes.retain(|n| n.t < end);
    notes.iter_mut().for_each(|n| n.len = n.len.min(end - n.t));
    Some(bars)
}