//! Звук на дорожках вкладки «Arrange»: волна, края, растяжка, меню куска и импорт в трек.
use super::notes::Edit;
use super::song::{Menu, ROW};
use super::*;
use crate::tape::{self, Cut, Peaks};

/// Высота полоски с именем на куске и на блоке.
pub const CAP: f32 = 15.0;
/// Звук длиннее этого, в секундах, это уже не удар и не нота: ему место прямо в треке.
const LONG: f64 = 8.0;

/// За что взялись мышью.
#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Body,
    Left,
    Right,
    Stretch,
    FadeIn,
    FadeOut,
}

impl Side {
    pub fn tip(self) -> &'static str {
        match self {
            Side::Body => "Drag moves the sound, Ctrl+drag copies it. Right click: volume, pitch and speed. Shift turns the grid off",
            Side::Left | Side::Right => "Drag to trim the sound. Nothing is lost: pull the edge back and the sound returns",
            Side::Stretch => "Drag to stretch the sound to a new length. The pitch stays the same",
            Side::FadeIn => "Drag to make the sound start smoothly",
            Side::FadeOut => "Drag to make the sound end smoothly",
        }
    }

    pub fn cursor(self) -> CursorIcon {
        match self {
            Side::Body => CursorIcon::Grab,
            Side::Left | Side::Right => CursorIcon::ResizeHorizontal,
            Side::Stretch => CursorIcon::ResizeColumn,
            Side::FadeIn | Side::FadeOut => CursorIcon::PointingHand,
        }
    }
}

/// Линейка вкладки: переводит тики в точки экрана.
#[derive(Clone, Copy)]
pub struct Ruler {
    pub left: f32,
    /// Точек экрана на один тик.
    pub px: f32,
}

impl Ruler {
    pub fn x(&self, tick: f64) -> f32 {
        self.left + (tick * self.px as f64) as f32
    }

    /// Прямоугольник куска в строке с верхом `top`.
    pub fn frame(&self, c: &Cut, clock: &Clock, top: f32) -> Rect {
        let (a, b) = (self.x(c.t as f64), self.x(c.end(clock)));
        Rect::from_min_max(pos2(a + 0.5, top + 2.0), pos2((b - 0.5).max(a + 3.0), top + ROW - 2.0))
    }

    /// Точек экрана в секунде рядом с куском.
    fn second(&self, c: &Cut, clock: &Clock) -> f32 {
        clock.bpm(c.t as f64) / 60.0 * PPQ as f32 * self.px
    }

    /// Ручки плавного начала и конца.
    fn fades(&self, c: &Cut, clock: &Clock, b: Rect) -> [Pos2; 2] {
        let s = self.second(c, clock);
        let y = b.top() + CAP + 7.0;
        let far = (b.width() - 24.0).max(0.0);
        [pos2(b.left() + 12.0 + (c.fade[0] * s).min(far), y), pos2(b.right() - 12.0 - (c.fade[1] * s).min(far), y)]
    }

    pub fn side(&self, c: &Cut, clock: &Clock, b: Rect, m: Pos2) -> Side {
        let edge = (b.width() * 0.25).min(8.0);
        let cap = m.y < b.top() + CAP;
        if b.width() > 56.0 && !cap {
            let [i, o] = self.fades(c, clock, b);
            if i.distance(m) < 7.0 {
                return Side::FadeIn;
            }
            if o.distance(m) < 7.0 {
                return Side::FadeOut;
            }
        }
        if m.x < b.left() + edge {
            Side::Left
        } else if m.x > b.right() - edge {
            if cap { Side::Stretch } else { Side::Right }
        } else {
            Side::Body
        }
    }

    /// Плавное начало или конец в секундах, если ручку привели в точку `x`.
    pub fn fade_to(&self, c: &Cut, clock: &Clock, side: Side, x: f32) -> [f32; 2] {
        let (s, mut f) = (self.second(c, clock), c.fade);
        let b = self.frame(c, clock, 0.0);
        let whole = (clock.sec(c.end(clock)) - clock.sec(c.t as f64)) as f32;
        let k = (side == Side::FadeOut) as usize;
        let far = if k == 0 { x - b.left() - 12.0 } else { b.right() - 12.0 - x };
        f[k] = (far / s).clamp(0.0, (whole - f[1 - k]).max(0.0));
        if f[k] < 0.01 {
            f[k] = 0.0;
        }
        f
    }
}

/// Строка с ползунком в меню куска. Двойной щелчок возвращает исходное.
#[allow(clippy::too_many_arguments)]
fn tune(ui: &mut Ui, th: &Th, name: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, step: f64, log: bool, def: f32, text: impl Fn(f32) -> String) {
    ui.horizontal(|ui| {
        ui.set_height(28.0);
        ui.spacing_mut().item_spacing.x = 0.0;
        let (r, _) = ui.allocate_exact_size(vec2(136.0, 28.0), Sense::hover());
        ui.painter().text(r.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, fit(ui.painter(), tr(name), font(13.5), 122.0), font(13.5), th.dim);
        ui.spacing_mut().slider_width = 112.0;
        let s = ui.add(Slider::new(v, range).logarithmic(log).step_by(step).show_value(false));
        mark(ui.ctx(), &format!("tune {name}"), s.rect);
        if s.double_clicked() {
            *v = def;
        }
        let (r, _) = ui.allocate_exact_size(vec2(64.0, 28.0), Sense::hover());
        ui.painter().text(r.right_center() - vec2(6.0, 0.0), Align2::RIGHT_CENTER, text(*v), font(13.0), th.text);
    });
}

impl App {
    /// Дорожки со звуком, у которых в треке есть своя строка. Пустая строка ждёт, пока звук поставят.
    pub fn sound_rows(&self) -> Vec<usize> {
        let idle = |t: &Track| !self.p.parts.iter().any(|x| x.notes.get(&t.id).is_some_and(|v| !v.is_empty()));
        let own = |t: &Track| t.inst.kind == InstKind::Sampler && !t.inst.sample.is_empty() && (!t.cuts.is_empty() || idle(t));
        self.p.tracks.iter().enumerate().filter(|x| own(x.1)).map(|x| x.0).collect()
    }

    /// Длина записи дорожки в секундах.
    pub fn whole(&self, i: usize) -> Option<f64> {
        self.sample(i).map(|s| s.l.len() as f64 / s.sr as f64)
    }

    /// Волна записи для рисования. Считается один раз на файл.
    pub fn peaks(&mut self, i: usize) -> Option<Arc<Peaks>> {
        let s = self.sample(i)?;
        let key = (Arc::as_ptr(&s) as usize, s.l.len());
        let name = &self.p.tracks[i].inst.sample;
        if let Some((k, p)) = self.song.peaks.get(name) {
            if *k == key {
                return Some(p.clone());
            }
        }
        let p = Arc::new(Peaks::new(&s));
        self.song.peaks.insert(name.clone(), (key, p.clone()));
        Some(p)
    }

    /// Табличка строки со звуком.
    pub fn sound_head(&mut self, ui: &mut Ui, i: usize) {
        let th = self.th();
        let (head, adv) = (self.song_head(), self.set.advanced);
        let (rect, _) = ui.allocate_exact_size(vec2(head, ROW), Sense::hover());
        let rect = rect.shrink2(vec2(0.0, 2.0));
        let r = ui.interact(rect, ui.scope_id().with(("sh", i)), Sense::click());
        let t = &self.p.tracks[i];
        let p = ui.painter_at(rect);
        plaque(&p, &th, rect, col(t.color), false, r.hovered());
        let room = head - if adv { 48.0 } else { 104.0 };
        let ink = if t.mute { th.mute } else { th.text };
        p.text(rect.left_top() + vec2(14.0, 15.0), Align2::LEFT_CENTER, fit(&p, tr(&t.name), font(14.0), room), font(14.0), ink);
        let about = match self.whole(i) {
            None => tr("File not found").to_string(),
            Some(s) => t!("Sound, {}", format!("{}:{:02}", s as u32 / 60, s as u32 % 60)),
        };
        let end = p.text(rect.left_top() + vec2(14.0, 33.0), Align2::LEFT_CENTER, fit(&p, &about, font(12.0), room - 16.0), font(12.0), th.mute);
        self.snow(&p, i, end.right_center() + vec2(11.0, 0.0));
        let (mute, name) = (t.mute, tr(&t.name).to_string());
        hint(&r, "This row holds a sound file. Right click shows actions");
        if r.clicked() {
            self.pick_track(i);
        }
        if r.double_clicked() {
            self.rename = Some((Named::Track(i), name));
        }
        r.context_menu(|ui| self.track_menu(ui, i));
        let b = |k: f32, w: f32| Rect::from_center_size(pos2(rect.right() - k, rect.center().y), vec2(w, 22.0));
        if mini(ui, &th, b(19.0, 22.0), ui.scope_id().with(("sm", i)), "M", mute.then_some(th.bad), "Mute: silences this sound in the song") {
            self.p.tracks[i].mute = !mute;
        }
        if adv {
            return;
        }
        let voice = self.is_voice(i);
        let name = if voice { "Takes" } else { "Mixer" };
        let w = (p.layout_no_wrap(tr(name).into(), font(12.0), th.text).size().x + 16.0).clamp(48.0, 78.0);
        let at = b(34.0 + w * 0.5, w);
        if voice {
            let open = self.song.unfold == Some(self.p.tracks[i].id);
            mark(ui.ctx(), "Takes", at);
            if mini(ui, &th, at, ui.scope_id().with(("sx", i)), name, open.then_some(mix(th.key, th.text, 0.22)), "Shows every take you recorded, to build the best one from pieces") {
                self.show_takes(i);
            }
        } else if mini(ui, &th, at, ui.scope_id().with(("sx", i)), name, None, "Opens the mixer: volume and effects of this sound") {
            self.pick_track(i);
            self.open_tab(Tab::Mixer);
        }
    }

    /// Рисует кусок: полоску с именем, волну с учётом громкости и плавных краёв.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_cut(&self, p: &Painter, ruler: &Ruler, b: Rect, i: usize, c: &Cut, peaks: Option<&Peaks>, clock: &Clock, hot: bool) {
        let th = self.th();
        let t = &self.p.tracks[i];
        let quiet = t.mute || c.mute;
        let color = if quiet { mix(th.well, col(t.color), 0.35) } else { col(t.color) };
        p.rect_filled(b, 3, mix(th.well, color, 0.2));
        p.rect_filled(Rect::from_min_size(b.min, vec2(b.width(), CAP)), CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, color);
        let field = Rect::from_min_max(pos2(b.left(), b.top() + CAP + 1.0), pos2(b.right(), b.bottom() - 1.0));
        let seen = field.intersect(p.clip_rect());
        let level = 10f32.powf(c.db / 20.0) * 0.92;
        let s = ruler.second(c, clock);
        if let (Some(pk), true) = (peaks, seen.width() > 0.0) {
            let ink = mix(color, th.text, 0.25);
            let half = field.height() / 2.0;
            let mut mesh = Mesh::default();
            let (mut x, end) = (seen.left().floor().max(field.left()), seen.right());
            let sec = |x: f32| c.src(((x - ruler.left) / ruler.px) as f64, clock).clamp(c.from, c.from + c.secs);
            let mut from = sec(x);
            while x < end {
                let to = sec(x + 1.0);
                let ramp = |d: f32, f: f32| if f > 0.0 { let q = (d / s / f).clamp(0.0, 1.0); q * q * (3.0 - 2.0 * q) } else { 1.0 };
                let g = level * ramp(x - b.left(), c.fade[0]) * ramp(b.right() - x, c.fade[1]);
                let (lo, hi) = pk.get(from, to);
                let y = |v: f32| field.center().y - (v * g).clamp(-1.0, 1.0) * half;
                let (top, low) = (y(hi) - 0.5, y(lo) + 0.5);
                mesh.add_colored_rect(Rect::from_min_max(pos2(x, top), pos2((x + 1.0).min(end), low)), ink);
                from = to;
                x += 1.0;
            }
            p.add(mesh);
        }
        // Плавный край виден линией, даже когда мышь далеко.
        let [i0, o0] = ruler.fades(c, clock, b);
        let line = Stroke::new(1.0, alpha(th.text, 0.55));
        if c.fade[0] > 0.0 {
            p.line_segment([field.left_bottom(), pos2(b.left() + (c.fade[0] * s).min(b.width()), field.top())], line);
        }
        if c.fade[1] > 0.0 {
            p.line_segment([field.right_bottom(), pos2(b.right() - (c.fade[1] * s).min(b.width()), field.top())], line);
        }
        let mut room = b.width() - 10.0;
        if hot && b.width() > 56.0 {
            for q in [i0, o0] {
                p.circle(q, 3.5, th.well, Stroke::new(1.5, th.text));
            }
            // Стрелки на полоске: за это место кусок растягивается.
            let (y, x, ink) = (b.top() + CAP * 0.5, b.right() - 4.0, on(color));
            for (tip, d) in [(x, -3.0), (x - 11.0, 3.0)] {
                p.line(vec![pos2(tip + d, y - 3.0), pos2(tip, y), pos2(tip + d, y + 3.0)], Stroke::new(1.2, ink));
            }
            p.hline(Rangef::new(x - 11.0, x), y, Stroke::new(1.2, ink));
            room -= 18.0;
        }
        let mut name = tr(&t.name).to_string();
        let speed = c.speed(clock);
        if (speed - 1.0).abs() > 0.004 {
            name += &format!("  {:.0}%", speed * 100.0);
        }
        if c.pitch != 0.0 {
            name += &format!("  {:+}", c.pitch);
        }
        p.text(b.left_top() + vec2(5.0, 7.5), Align2::LEFT_CENTER, fit(p, &name, font(11.5), room), font(11.5), on(color));
    }

    /// Ставит звук дорожки в тик `at`. Если впереди тесно, лишнее прячется за правым краем.
    pub fn place_sound(&mut self, i: usize, at: u32) -> Option<u32> {
        let whole = self.whole(i)?;
        let clock = Clock::new(&self.p);
        let bpm = tape::named_bpm(&self.p.tracks[i].inst.sample).filter(|_| whole < 60.0);
        let mut x = Cut { bpm: bpm.unwrap_or(0.0), ..Cut::new(self.p.new_id(), at, whole) };
        let t = &mut self.p.tracks[i];
        let next = t.cuts.iter().map(|q| q.t).filter(|q| *q > at).min();
        if let Some(n) = next.filter(|n| (*n as f64) < x.end(&clock)) {
            x.trim_right(n as f64, whole, &clock);
        }
        tape::put(&mut t.cuts, x, &mut self.p.next_id, &clock);
        self.song.sel.clear();
        self.song.cuts = vec![(self.p.tracks[i].id, x.id)];
        self.song.framed = false;
        self.pick_track(i);
        Some(x.id)
    }

    /// Кладёт звук прямо в трек, на такт с курсором. Тот же файл ложится на свою прежнюю строку.
    pub fn lay_sound(&mut self, key: String, title: &str) {
        let long = self.p.bar();
        let now = if self.playing() { self.pos() } else { self.cursor };
        let at = if self.song_mode { (now / long as f64) as u32 * long } else { 0 };
        let free = |i: &usize| {
            let t = &self.p.tracks[*i];
            let clock = Clock::new(&self.p);
            t.inst.sample == key && t.cuts.iter().all(|c| c.t > at || c.end(&clock) <= at as f64 + 0.5)
        };
        let i = self.sound_rows().into_iter().find(free).unwrap_or_else(|| {
            let mut inst = Instrument::new(InstKind::Sampler);
            inst.sample = key;
            self.p.add_track(title, inst)
        });
        self.set_song_mode(true);
        self.open_tab(Tab::Song);
        self.place_sound(i, at);
        self.song.show = true;
        let own = tape::named_bpm(&self.p.tracks[i].inst.sample).filter(|_| self.whole(i).is_some_and(|w| w < 60.0));
        self.note(
            match own {
                Some(v) => t!("Sound placed at bar {}. Its name says {} BPM, so it follows the tempo of the track", at / long + 1, v),
                None => t!("Sound placed at bar {}", at / long + 1),
            },
            false,
        );
    }

    /// Нужна ли звуку своя строка в треке, или это удар для сэмплера.
    pub fn for_track(&self, secs: f64) -> bool {
        self.tab == Tab::Song || secs > LONG
    }

    pub fn chosen_cuts(&self) -> Vec<(usize, Cut)> {
        let find = |(tid, id): &(u32, u32)| {
            let i = self.p.tracks.iter().position(|t| t.id == *tid)?;
            Some((i, *self.p.tracks[i].cuts.iter().find(|c| c.id == *id)?))
        };
        self.song.cuts.iter().filter_map(find).collect()
    }

    /// Возвращает дорожки к тому, что было до жеста, и кладёт поверх куски `list`.
    pub fn lay_cuts(&mut self, list: &[(usize, Cut)]) {
        for (t, v) in self.p.tracks.iter_mut().zip(&self.song.cuts_base) {
            t.cuts.clone_from(v);
        }
        self.p.next_id = self.song.ids[1];
        let clock = Clock::new(&self.p);
        self.song.cuts.clear();
        for (i, x) in list {
            if let Some(t) = self.p.tracks.get_mut(*i) {
                tape::put(&mut t.cuts, *x, &mut self.p.next_id, &clock);
                self.song.cuts.push((t.id, x.id));
            }
        }
    }

    /// Режет выделенные куски у курсора. Если курсор не на них, даёт нож.
    pub fn split_cuts(&mut self) {
        let at = if self.playing() { self.pos() } else { self.cursor }.round() as u32;
        let clock = Clock::new(&self.p);
        let mut n = 0;
        for (i, c) in self.chosen_cuts() {
            let mut one = vec![c];
            if tape::split(&mut one, at, &mut self.p.next_id, &clock) > 0 {
                let t = &mut self.p.tracks[i];
                t.cuts.retain(|x| x.id != c.id);
                t.cuts.extend(one);
                t.cuts.sort_by_key(|x| x.t);
                n += 1;
            }
        }
        if n == 0 || !self.song_mode {
            self.song.knife = true;
            self.note(tr("Now click the sound where it should be cut"), false);
        }
    }

    /// Меню куска: сверху ползунки, ниже действия. Меняются все выделенные куски сразу.
    pub fn cut_menu(&mut self, ui: &mut Ui, i: usize, id: u32, tick: u32) {
        let th = self.th();
        ui.set_width(316.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        let Some(c) = self.p.tracks.get(i).and_then(|t| t.cuts.iter().find(|c| c.id == id)).copied() else { return ui.close() };
        let clock = Clock::new(&self.p);
        let mut x = c;
        tune(ui, &th, "Volume", &mut x.db, -36.0..=12.0, 0.5, false, 0.0, |v| format!("{v:+.1} {}", tr("dB")));
        tune(ui, &th, "Pitch", &mut x.pitch, -12.0..=12.0, 1.0, false, 0.0, |v| format!("{v:+}"));
        let old = c.speed(&clock) * 100.0;
        let mut speed = old;
        tune(ui, &th, "Speed", &mut speed, 25.0..=400.0, 0.0, true, 100.0, |v| format!("{v:.0}%"));
        let speed = speed.round();
        let whole = (clock.sec(c.end(&clock)) - clock.sec(c.t as f64)) as f32;
        let secs = |v: f32| format!("{v:.2} {}", tr("s"));
        tune(ui, &th, "Fade in", &mut x.fade[0], 0.0..=whole.min(10.0), 0.0, false, 0.0, secs);
        tune(ui, &th, "Fade out", &mut x.fade[1], 0.0..=whole.min(10.0), 0.0, false, 0.0, secs);
        ui.separator();
        let follow = c.bpm > 0.0;
        let own = |c: &Cut, k: f32| clock.bpm(c.t as f64) / k;
        // Что поменяли у этого куска, меняется и у остальных выделенных.
        let mut list = self.chosen_cuts();
        if choice(ui, &th, tr("Follow the tempo"), follow) {
            list.iter_mut().for_each(|(_, q)| q.bpm = if follow { 0.0 } else { own(q, 1.0) });
        }
        if (speed - old).abs() >= 0.5 && (speed - old.round()).abs() >= 0.5 {
            list.iter_mut().for_each(|(_, q)| q.bpm = own(q, speed / 100.0));
        }
        if x.db != c.db {
            list.iter_mut().for_each(|(_, q)| q.db = x.db);
        }
        if x.pitch != c.pitch {
            list.iter_mut().for_each(|(_, q)| q.pitch = x.pitch);
        }
        for k in 0..2 {
            if x.fade[k] != c.fade[k] {
                list.iter_mut().for_each(|(_, q)| q.fade[k] = x.fade[k]);
            }
        }
        if item(ui, "Fit to whole bars") {
            let (long, unit) = (self.p.bar() as f64, self.p.meter().unit as f64);
            for (_, q) in &mut list {
                let len = q.end(&clock) - q.t as f64;
                let want = if len < long * 0.75 { (len / unit).round().max(1.0) * unit } else { (len / long).round() * long };
                q.stretch(q.t as f64 + want, &clock);
            }
        }
        if item(ui, "Turn into notes") {
            self.voice_to_notes(i);
            return ui.close();
        }
        if item(ui, "Back to the original sound") {
            list.iter_mut().for_each(|(_, q)| (q.bpm, q.pitch, q.db, q.fade) = (0.0, 0.0, 0.0, [0.0; 2]));
        }
        if list != self.chosen_cuts() {
            self.lay_cuts(&list);
        }
        ui.separator();
        if tick > c.t && (tick as f64) < c.end(&clock) && item(ui, "Split here") {
            tape::split(&mut self.p.tracks[i].cuts, tick, &mut self.p.next_id, &clock);
            ui.close();
        }
        for (e, name, keys) in [(Edit::Copy, "Copy", "Ctrl+C"), (Edit::Cut, "Cut", "Ctrl+X"), (Edit::Double, "Duplicate", "Ctrl+D"), (Edit::Delete, "Delete", "Del")] {
            if item_key(ui, name, keys) {
                self.song_edit(e);
                ui.close();
            }
        }
    }

    /// Открывает меню выделенного куска у точки `at`.
    pub fn open_cut_menu(&mut self, at: Pos2, tick: u32) {
        let Some(&(i, c)) = self.chosen_cuts().first() else { return };
        self.grab_blocks(false);
        self.song.menu = Some(Menu { at, on: Some(song::On::Cut(i, c.id)), tick });
    }
}
