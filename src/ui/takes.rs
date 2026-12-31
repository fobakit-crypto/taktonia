//! Запись голоса дублями: строки дублей под дорожкой, выбор лучших мест мышью.
use super::clips::Ruler;
use super::song::grid;
use super::*;
use crate::tape::Peaks;
use crate::takes::{self, Take};
use crate::voice::Sample;

/// Высота строки одного дубля.
pub const TAKE: f32 = 36.0;

/// Запись, которая идёт прямо сейчас.
pub struct Rec {
    pub mic: Mic,
    /// С какого тика играет трек.
    pub t: u32,
    /// Сколько микрофон слушал до старта трека, в секундах. Нужно, только если часы звуковой карты молчат.
    pub lead: f32,
    /// Дорожка, на которую пишется ещё один дубль. Её саму в это время не слышно.
    pub into: Option<u32>,
    /// Напевают мелодию: из записи получатся ноты.
    pub hum: bool,
}

fn length(secs: f64) -> String {
    format!("{}:{:02}", secs as u32 / 60, secs as u32 % 60)
}

impl App {
    /// Записан ли звук дорожки в самой программе.
    pub fn is_voice(&self, i: usize) -> bool {
        let t = &self.p.tracks[i];
        !t.takes.is_empty() || t.inst.kind == InstKind::Sampler && Path::new(&t.inst.sample).parent() == Some(&io::home().join("Recordings"))
    }

    /// Начинает запись голоса. С `into` это ещё один дубль на ту же дорожку.
    pub fn toggle_voice(&mut self, into: Option<u32>) {
        if self.mic.is_some() {
            self.stop();
            return;
        }
        match Mic::start(self.set.mic.as_deref()) {
            Ok(mic) => {
                self.set.last_mic = Some(mic.name.clone());
                self.set_song_mode(true);
                let t = self.take_start(into);
                self.mic = Some(Rec { mic, t, lead: 0.0, into, hum: false });
                // Прежние дубли замолкают, для этого нужен новый снимок проекта.
                self.sent = None;
                self.count_from(t as f64);
                self.rec_lead();
            }
            Err(e) => self.note(t!("{}. Check the microphone and its permission in Windows settings", e), true),
        }
    }

    /// Запоминает, сколько микрофон слушает до старта музыки вместе с отсчётом.
    pub fn rec_lead(&mut self) {
        let wait = self.counting() as f64 * self.clock().sec(self.p.meter().unit as f64);
        if let Some(r) = &mut self.mic {
            r.lead = r.mic.seconds() + wait as f32;
        }
    }

    /// Откуда писать: с такта под курсором, а новый дубль с начала прежнего, если курсор стоит в стороне.
    fn take_start(&self, into: Option<u32>) -> u32 {
        let long = self.p.bar();
        let here = (self.cursor / long as f64) as u32 * long;
        // Кусок на линейке важнее: дубли пишутся по его кругу.
        if let Some(z) = self.zone_on().filter(|z| self.cursor < z.end as f64) {
            return here.max(z.t);
        }
        let clock = self.clock();
        let list = into.and_then(|id| self.p.tracks.iter().find(|t| t.id == id)).map(|t| t.takes.clone()).unwrap_or_default();
        let ends = list.iter().map(|x| x.cut(0).end(&clock)).fold(0.0, f64::max);
        match list.iter().map(|x| x.t).min() {
            Some(first) if here < first || here as f64 >= ends => first,
            _ => here,
        }
    }

    pub fn finish_voice(&mut self) {
        let Some(Rec { mic, t, lead, into, hum }) = self.mic.take() else { return };
        self.sent = None;
        self.send(Cmd::Metronome(self.metronome));
        // Остановили ещё во время отсчёта: записывать было нечего.
        if self.shared.start_ns.load(Relaxed) == 0 && self.out.is_some() {
            return self.note(tr("Recording cancelled"), false);
        }
        // Отрезаем время до старта трека и задержку звуковой карты.
        let secs = self.cut_at(&mic, lead as f64);
        let early = if hum { secs.min(super::hum::EARLY) } else { 0.0 };
        let secs = secs - early;
        let mut s = mic.finish();
        let cut = ((secs * s.sr as f64) as usize).min(s.l.len());
        s.l.drain(..cut);
        s.r.drain(..cut);
        if s.l.len() < (s.sr * 0.3) as usize {
            return self.note(tr("The recording is too short"), true);
        }
        if hum {
            return self.keep_hum(&s, early);
        }
        self.keep_voice(s, t, into);
    }

    /// Файл, в который можно дописать дубль: свой, и на диске в нём ровно то, что в памяти.
    fn own_file(&self, i: usize, old: &Sample) -> Option<PathBuf> {
        let f = PathBuf::from(&self.p.tracks[i].inst.sample);
        let ours = f.parent() == Some(&io::home().join("Recordings"));
        let same = std::fs::metadata(&f).is_ok_and(|m| m.len() == 44 + old.l.len() as u64 * 4);
        (ours && same).then_some(f)
    }

    /// Кладёт запись в трек: на новую дорожку или дублем к прежней.
    pub fn keep_voice(&mut self, s: Sample, t: u32, into: Option<u32>) {
        let clock = self.clock();
        let secs = s.l.len() as f64 / s.sr as f64;
        let list = takes::passes(secs, t, &|at| self.p.lap(at, self.loop_song), &clock);
        let track = into.and_then(|id| self.p.tracks.iter().position(|t| t.id == id));
        let old = track.and_then(|i| Some((i, self.sample(i)?)));
        let file = old.as_ref().and_then(|(i, o)| self.own_file(*i, o));
        let (s, base) = old.as_ref().map(|(_, o)| takes::join(o, &s)).unwrap_or((s, 0.0));
        let dir = io::home().join("Recordings");
        let mut n = 1;
        while dir.join(format!("Voice {n}.wav")).exists() {
            n += 1;
        }
        // Новое дописано в конец, поэтому старые проекты с этим файлом звучат как раньше.
        let file = file.unwrap_or_else(|| dir.join(format!("Voice {n}.wav")));
        let data: Vec<f32> = s.l.iter().zip(&s.r).flat_map(|(a, b)| [*a, *b]).collect();
        if let Err(e) = io::write_safe(&file, &io::wav_bytes(&data, s.sr as u32)) {
            return self.note(e, true);
        }
        let key = file.to_string_lossy().to_string();
        let mut b = (*self.bank).clone();
        b.insert(key.clone(), Arc::new(s));
        self.bank = Arc::new(b);
        let i = match old {
            Some((i, _)) => {
                self.first_take(i, base);
                self.p.tracks[i].inst.sample = key;
                i
            }
            None => {
                let mut inst = Instrument::new(InstKind::Sampler);
                inst.sample = key;
                self.voice_track(&t!("Voice {}", n), inst)
            }
        };
        let k0 = self.p.tracks[i].takes.len();
        self.p.tracks[i].takes.extend(list.iter().map(|x| Take { from: x.from + base, ..*x }));
        // Звучит последний полный круг. Недопетый хвост остаётся в списке, но прежний круг не портит.
        let whole = list.iter().map(|x| x.secs).fold(0.0, f64::max);
        for (k, _) in list.iter().enumerate().filter(|(_, x)| x.secs > whole * 0.5) {
            takes::pick(&mut self.p.tracks[i], k0 + k, None, &mut self.p.next_id, &clock);
        }
        let id = self.p.tracks[i].id;
        self.song.clear();
        self.song.unfold = Some(id);
        self.song.reveal = true;
        self.pick_track(i);
        self.sent = None;
        if !self.set.advanced {
            self.tab = Tab::Song;
        }
        let name = tr(&self.p.tracks[i].name).to_string();
        self.note(
            match self.p.tracks[i].takes.len() {
                1 => t!("Recorded: {}. Pitch correction is in the mixer, under Add effect", name),
                n => t!("Takes: {}. Drag over any take to use just that piece", n),
            },
            false,
        );
    }

    /// Дорожка для голоса с обычной обработкой.
    fn voice_track(&mut self, name: &str, inst: Instrument) -> usize {
        let t = self.p.add_track(name, inst);
        for (k, set) in [(FxKind::Eq, vec![(0, 100.0f32)]), (FxKind::Comp, vec![]), (FxKind::Reverb, vec![(4, 0.12)])] {
            let mut f = self.p.make_fx(k);
            for (i, v) in set {
                f.p[i] = v;
            }
            self.p.tracks[t].fx.push(f);
        }
        t
    }

    /// У записей из прежних версий списка дублей нет: первым становится то, что записано.
    fn first_take(&mut self, i: usize, secs: f64) {
        let clock = self.clock();
        let t = &mut self.p.tracks[i];
        if t.takes.is_empty() {
            let at = t.cuts.first().map_or(0.0, |c| c.tick(0.0, &clock)).max(0.0);
            t.takes.push(Take { t: at.round() as u32, from: 0.0, secs });
        }
    }

    /// Открывает или прячет строки дублей.
    pub fn show_takes(&mut self, i: usize) {
        let id = self.p.tracks[i].id;
        if self.song.unfold == Some(id) {
            self.song.unfold = None;
            return;
        }
        if let Some(secs) = self.whole(i) {
            self.first_take(i, secs);
        }
        self.song.unfold = Some(id);
        self.open_tab(Tab::Song);
    }

    /// Какая строка со звуком раскрыта: её номер и высота того, что под ней.
    pub fn unfolded(&self, sounds: &[usize]) -> Option<(usize, f32)> {
        let k = sounds.iter().position(|i| Some(self.p.tracks[*i].id) == self.song.unfold && self.is_voice(*i))?;
        Some((k, (self.p.tracks[sounds[k]].takes.len() + 1) as f32 * TAKE))
    }

    /// Таблички дублей слева и кнопка «Ещё дубль».
    pub fn take_heads(&mut self, ui: &mut Ui, i: usize) {
        let th = self.th();
        let head = self.song_head();
        for (k, x) in self.p.tracks[i].takes.clone().iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(head, TAKE), Sense::hover());
            let rect = Rect::from_min_max(rect.min + vec2(12.0, 2.0), rect.max - vec2(0.0, 2.0));
            let r = ui.interact(rect, ui.scope_id().with(("take-head", i, k)), Sense::click());
            let p = ui.painter_at(rect);
            let on_ = !takes::used(&self.p.tracks[i], k).is_empty();
            plaque(&p, &th, rect, if on_ { col(self.p.tracks[i].color) } else { th.line }, false, r.hovered());
            p.text(rect.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, t!("Take {}", k + 1), font(13.0), if on_ { th.text } else { th.dim });
            p.text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, length(x.secs), font(12.0), th.mute);
            mark(ui.ctx(), &format!("take {}", k + 1), rect);
            hint(&r, "Click uses the whole take, right click shows actions");
            if r.clicked() {
                self.use_take(i, k, None);
            }
            r.context_menu(|ui| self.take_menu(ui, i, k));
        }
        let (rect, _) = ui.allocate_exact_size(vec2(head, TAKE), Sense::hover());
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(0.0, 4.0))).layout(Layout::right_to_left(Align::Center)));
        let on_ = self.mic.is_some();
        let r = btn(&mut ui, &th, if on_ { "Stop recording" } else { "Another take" }, if on_ { Look::Lamp(true) } else { Look::Key });
        hint(&r, "Records one more take in the same place. The earlier ones stay in the list. If the song loops, every round becomes a take");
        if r.clicked() {
            self.toggle_voice(Some(self.p.tracks[i].id));
        }
    }

    fn take_menu(&mut self, ui: &mut Ui, i: usize, k: usize) {
        ui.set_width(230.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        if item(ui, "Use the whole take") {
            self.use_take(i, k, None);
            ui.close();
        }
        if item(ui, "Delete take") {
            takes::drop_take(&mut self.p.tracks[i], k);
            ui.close();
        }
    }

    /// Голос подвинули целиком: дубли едут следом, чтобы следующий кусок встал на своё место.
    pub fn drag_takes(&mut self, d: i64) {
        if d == 0 || self.song.ids[0] != self.song.ids[1] {
            return;
        }
        for (i, t) in self.p.tracks.iter_mut().enumerate().filter(|x| !x.1.takes.is_empty()) {
            let moved = self.song.cuts_orig.iter().filter(|x| x.0 == i).count();
            if moved > 0 && self.song.cuts_was.get(i).is_some_and(|v| v.len() == moved) {
                t.takes.iter_mut().for_each(|x| x.t = (x.t as i64 + d).max(0) as u32);
            }
        }
    }

    fn use_take(&mut self, i: usize, k: usize, span: Option<(u32, u32)>) {
        let clock = self.clock();
        takes::pick(&mut self.p.tracks[i], k, span, &mut self.p.next_id, &clock);
        self.song.clear();
    }

    /// Строки дублей в самом треке. Протяжка берёт кусок, щелчок весь дубль.
    pub fn take_lanes(&mut self, ui: &mut Ui, p: &Painter, area: Rect, ruler: &Ruler, i: usize, peaks: Option<&Peaks>, clock: &Clock) {
        let th = self.th();
        let list = self.p.tracks[i].takes.clone();
        let r = ui.interact(area, ui.scope_id().with("take-lanes"), Sense::click_and_drag());
        p.rect_filled(area, 0, mix(th.well, th.card, 0.6));
        let color = col(self.p.tracks[i].color);
        let lane = |k: usize| Rect::from_min_size(pos2(area.left(), area.top() + k as f32 * TAKE), vec2(area.width(), TAKE));
        let row = |y: f32| ((y - area.top()) / TAKE).max(0.0) as usize;
        for (k, x) in list.iter().enumerate() {
            let c = x.cut(0);
            let b = Rect::from_min_max(pos2(ruler.x(c.t as f64) + 0.5, lane(k).top() + 2.0), pos2(ruler.x(c.end(clock)) - 0.5, lane(k).bottom() - 2.0));
            let seen = b.intersect(p.clip_rect());
            if seen.width() <= 0.0 {
                continue;
            }
            p.rect_filled(b, 3, mix(th.well, th.key, 0.5));
            let sec = |px: f32| c.src(((px - ruler.left) / ruler.px) as f64, clock).clamp(c.from, c.from + c.secs);
            let used = takes::used(&self.p.tracks[i], k);
            for (a, z) in &used {
                let q = Rect::from_min_max(pos2(ruler.x(c.tick(*a, clock)), b.top()), pos2(ruler.x(c.tick(*z, clock)), b.bottom()));
                p.rect_filled(q.intersect(b), 3, mix(th.well, color, 0.3));
            }
            if let Some(pk) = peaks {
                let mut mesh = Mesh::default();
                let (mut px, half) = (seen.left().floor(), b.height() / 2.0 - 2.0);
                let mut from = sec(px);
                while px < seen.right() {
                    let to = sec(px + 1.0);
                    let (lo, hi) = pk.get(from, to);
                    let on_ = used.iter().any(|s| from >= s.0 && from < s.1);
                    let y = |v: f32| b.center().y - v.clamp(-1.0, 1.0) * half;
                    let ink = if on_ { mix(color, th.text, 0.25) } else { alpha(th.dim, 0.6) };
                    mesh.add_colored_rect(Rect::from_min_max(pos2(px, y(hi) - 0.5), pos2((px + 1.0).min(seen.right()), y(lo) + 0.5)), ink);
                    from = to;
                    px += 1.0;
                }
                p.add(mesh);
            }
        }
        if let (true, Some(x)) = (std::mem::take(&mut self.song.reveal), list.last()) {
            // Новый дубль должен быть виден вместе с самой дорожкой и кнопкой под ним.
            let a = ruler.x(x.t as f64);
            let b = Rect::from_min_max(pos2(a, area.top() - super::song::ROW), pos2(a + ui.clip_rect().width() * 0.5, area.bottom()));
            ui.scroll_to_rect(b, None);
            self.song.rise = Some(b);
        }
        let tip = "Drag over a take to use that piece, click to use all of it";
        p.text(pos2(ui.clip_rect().left() + 16.0, lane(list.len()).center().y), Align2::LEFT_CENTER, tr(tip), font(13.0), th.mute);
        p.hline(area.x_range(), area.bottom(), Stroke::new(1.0, alpha(th.line, 0.7)));
        hint(&r, tip);
        // Издалека край встаёт на сетку, с Shift в любое место.
        let (from, now, free) = ui.input(|i| (i.pointer.press_origin(), i.pointer.interact_pos(), i.modifiers.shift));
        let snap = |x: f32| {
            let t = ((x - ruler.left) / ruler.px).max(0.0);
            let g = if free { 1 } else { grid(ruler.px * self.p.bar() as f32, self.p.meter(), 6.0) };
            (t / g as f32).round() as u32 * g
        };
        let over = r.hover_pos().map(|m| row(m.y)).filter(|k| *k < list.len());
        if over.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Text);
        }
        if let (true, Some(o), Some(m)) = (r.dragged_by(PointerButton::Primary) || r.drag_stopped_by(PointerButton::Primary), self.song.brush.or(from), now) {
            // После отпускания место нажатия уже забыто, поэтому помним его сами.
            self.song.brush = Some(o);
            let k = row(o.y);
            if k < list.len() {
                let (a, b) = (snap(o.x.min(m.x)), snap(o.x.max(m.x)));
                let q = Rect::from_min_max(pos2(ruler.x(a as f64), lane(k).top() + 2.0), pos2(ruler.x(b as f64), lane(k).bottom() - 2.0));
                p.rect(q, 0, alpha(th.text, 0.12), Stroke::new(1.0, th.text), StrokeKind::Inside);
                if r.drag_stopped() && b > a {
                    self.use_take(i, k, Some((a, b)));
                }
            }
            if r.drag_stopped() {
                self.song.brush = None;
            }
        }
        if let (true, Some(k)) = (r.clicked(), over) {
            self.use_take(i, k, None);
        }
        if r.secondary_clicked() {
            self.song.under = over;
        }
        if let Some(k) = self.song.under.filter(|k| *k < list.len()) {
            r.context_menu(|ui| self.take_menu(ui, i, k));
        }
    }
}