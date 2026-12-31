//! Стартовый экран: пьеса, нарисованная своими нотами, и выбор, с чего открывается программа.
use super::*;

/// Одна нота на картинке. Время в секундах от начала трека.
pub struct Dash {
    pub from: f32,
    pub to: f32,
    pub key: u8,
    pub color: usize,
    vel: f32,
}

pub struct Intro {
    name: String,
    about: &'static str,
    /// Имя файла человека: его не переводим.
    own: bool,
    pub dashes: Vec<Dash>,
    pub keys: (u8, u8),
    pub secs: f32,
    /// Когда картинку впервые показали: ноты падают на свои места.
    born: Option<Instant>,
}

/// Сколько секунд музыки видно сразу.
const SPAN: f32 = 9.0;

impl Intro {
    pub fn of(p: &Project, name: String, about: &'static str, own: bool) -> Self {
        let clock = Clock::new(p);
        let bar = p.bar();
        let tonal = p.tracks.iter().any(|t| t.inst.kind != InstKind::Drum && p.parts.iter().any(|x| x.notes.get(&t.id).is_some_and(|n| !n.is_empty())));
        let mut dashes = vec![];
        for part in p.parts.iter().filter(|x| !x.mute) {
            let long = part.ticks(bar) as i64;
            for c in &part.clips {
                let (from, to) = ((c.bar * bar) as i64, ((c.bar + c.len) * bar) as i64);
                for t in p.tracks.iter().filter(|t| !t.mute && !(tonal && t.inst.kind == InstKind::Drum)) {
                    for n in part.notes.get(&t.id).into_iter().flatten().filter(|n| !n.mute) {
                        // Паттерн повторяется, пока не кончится блок.
                        let mut at = from + n.t as i64 - (c.off * bar) as i64;
                        while at < to {
                            if at >= from {
                                let end = (at + n.len as i64).min(to);
                                dashes.push(Dash { from: clock.sec(at as f64) as f32, to: clock.sec(end as f64) as f32, key: n.key, color: t.color, vel: n.vel });
                            }
                            at += long;
                        }
                    }
                }
            }
        }
        dashes.sort_by(|a, b| a.from.total_cmp(&b.from));
        let keys = dashes.iter().fold((127, 0), |k, d| (d.key.min(k.0), d.key.max(k.1)));
        Self { name, about, own, dashes, keys, secs: clock.sec((p.song_bars() * bar) as f64) as f32, born: None }
    }

    /// `now` это место в секундах. Звучащие ноты светлее, отзвучавшие гаснут.
    fn draw(&mut self, ui: &Ui, th: &Th, r: Rect, now: f32, playing: bool) {
        let p = ui.painter_at(r);
        p.rect(r, 6, th.well, Stroke::new(1.0, th.line), StrokeKind::Inside);
        let age = self.born.get_or_insert_with(Instant::now).elapsed().as_secs_f32();
        let live = lively();
        if live && age < 2.0 {
            ui.ctx().request_repaint();
        }
        let left = (now - SPAN * 0.28).clamp(0.0, (self.secs - SPAN).max(0.0));
        let scale = (r.width() - 24.0) / SPAN;
        let x_of = |t: f32| r.left() + 12.0 + (t - left) * scale;
        let (low, high) = (self.keys.0 as f32, (self.keys.1 as f32).max(self.keys.0 as f32 + 12.0));
        let room = r.height() - 36.0;
        let thick = (room / (high - low)).clamp(4.5, 7.0) - 1.0;
        for d in &self.dashes {
            let (a, b) = (x_of(d.from), x_of(d.to));
            if b < r.left() || a > r.right() {
                continue;
            }
            // Слева направо, каждая нота с лёгким перелётом.
            let t = age - 0.5 * (a - r.left()) / r.width();
            if live && t < 0.0 {
                continue;
            }
            let fall = if live && t < 1.5 { -26.0 * (-6.0 * t).exp() * (14.0 * t).cos() } else { 0.0 };
            let since = now - d.from;
            let y = r.bottom() - 18.0 - (d.key as f32 - low) / (high - low) * room + fall;
            let mut c = mix(th.key, col(d.color), 0.5 + 0.5 * d.vel);
            if since >= 0.0 && playing {
                c = if now < d.to { mix(c, Color32::WHITE, 0.45) } else { mix(th.well, c, 0.55) };
            }
            p.rect_filled(Rect::from_min_max(pos2(a, y - thick * 0.5), pos2((b - 1.0).max(a + 2.0), y + thick * 0.5)), 1, c);
        }
        if playing || now > 0.0 {
            p.vline(x_of(now), Rangef::new(r.top() + 6.0, r.bottom() - 6.0), Stroke::new(1.5, th.lamp));
        }
    }
}

pub fn clock_text(s: f32) -> String {
    format!("{}:{:02}", s as u32 / 60, s as u32 % 60)
}

impl App {
    fn start_key(&self) -> &str {
        match self.set.start.as_str() {
            "" => styles::START[0].0,
            s => s,
        }
    }

    /// Открывает то, с чего человек хочет начинать. Стартовое окно остаётся поверх.
    pub fn begin(&mut self) {
        if self.start_key() == "last" {
            // Продолжаем с того же места: проект открыт как обычно, поверх него ничего нет.
            // Если в этой версии ещё ничего не открывали, подойдёт самый свежий файл из папки программы.
            let last = self.recent(1).pop().map(|x| x.0).or_else(|| files::gather(&[io::home()], &Self::autosave_path()).into_iter().next().map(|x| x.0));
            if let Some(f) = last {
                return self.open_path(&f);
            }
        }
        let mut shown = None;
        let p = match self.start_key() {
            "none" => None,
            "file" => {
                let f = self.set.start_file.clone().unwrap_or_default();
                match io::load_project(&f) {
                    Ok(mut p) => {
                        p.name = stem(&f);
                        shown = Some((p.name.clone(), "Your track", true));
                        Some(p)
                    }
                    Err(_) => {
                        self.note(t!("The start track was not found: {}", f.display()), true);
                        None
                    }
                }
            }
            k => {
                let s = styles::START.iter().find(|s| s.0 == k).unwrap_or(&styles::START[0]);
                shown = Some((s.1.to_string(), s.2, false));
                Some(styles::start(s.0))
            }
        };
        let p = p.unwrap_or_else(styles::blank);
        self.stay = Some(shown.map(|(name, about, own)| Intro::of(&p, name, about, own)));
        self.acts.push(Act::Load(Box::new(p), None));
    }

    fn set_start(&mut self, key: &str) {
        self.set.start = key.into();
        self.save_settings();
        if self.welcome {
            self.begin();
        } else {
            self.note(tr("Taktonia will open with this next time"), false);
        }
    }

    /// С чего открывается программа: готовая пьеса, свой трек или тишина.
    pub fn start_rows(&mut self, ui: &mut Ui) {
        let th = self.th();
        let now = self.start_key().to_string();
        if choice(ui, &th, tr("Last project"), now == "last") {
            self.set_start("last");
        }
        for (key, name, _) in styles::START {
            if choice(ui, &th, tr(name), now == key) {
                self.set_start(key);
            }
        }
        if let Some(f) = self.set.start_file.clone() {
            let name = fit(ui.painter(), &stem(&f), font(14.0), ui.available_width() - 40.0);
            if choice(ui, &th, &name, now == "file") {
                self.set_start("file");
            }
        }
        if choice(ui, &th, tr("No music"), now == "none") {
            self.set_start("none");
        }
        if let Some(f) = self.path.clone().filter(|f| self.set.start_file.as_ref() != Some(f)) {
            if item(ui, "Use the open track") {
                self.set.start_file = Some(f);
                self.set_start("file");
                ui.close();
            }
        }
        if item(ui, "Choose your own track") {
            ui.close();
            if let Some(f) = ask_file(|d| d.add_filter(tr("Taktonia project"), &["takt"]).set_directory(io::home()).pick_file()) {
                self.set.start_file = Some(f);
                self.set_start("file");
            }
        }
    }

    /// Картинка с пьесой и её кнопки. `high` это высота картинки, ноль прячет её в низком окне.
    pub fn intro_card(&mut self, ui: &mut Ui, high: f32) {
        let th = self.th();
        let Some(mut x) = self.intro.take() else { return };
        let playing = self.playing();
        let now = Clock::new(&self.p).sec(if playing { self.pos() } else { self.cursor }) as f32;
        let mut toggle = ui.input(|i| i.key_pressed(Key::Space)) && ui.memory(|m| m.focused().is_none());
        if high > 0.0 {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::click());
            x.draw(ui, &th, r, now, playing);
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, tr("Play the piece")));
            hint(&resp, "Play the piece");
            toggle |= resp.clicked();
        }
        let mut open = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let sign = if playing { Icon::Stop } else { Icon::Play };
            toggle |= transport(ui, &th, sign, 52.0, playing.then_some(th.lamp), "Play the piece").clicked();
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let name = fit(ui.painter(), if x.own { &x.name } else { tr(&x.name) }, bold(16.0), 290.0);
                ui.label(RichText::new(name).font(bold(16.0)).color(th.text));
                let time = if playing { format!("{} / {}", clock_text(now), clock_text(x.secs)) } else { clock_text(x.secs) };
                // Время видно всегда, описание уступает место кнопкам.
                let about = fit(ui.painter(), tr(x.about), font(12.5), 300.0 - 8.0 * time.len() as f32);
                ui.label(RichText::new(format!("{time}  {about}")).font(font(12.5)).color(th.dim));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                open = btn(ui, &th, "Open in the piano roll", Look::Key).clicked();
                let r = btn(ui, &th, "Start screen", Look::Menu);
                hint(&r, "What Taktonia opens with. Your own track opens as a copy, the file stays as it is");
                Popup::menu(&r).show(|ui| {
                    ui.set_width(250.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    self.start_rows(ui);
                });
            });
        });
        self.intro = Some(x);
        if toggle {
            self.toggle_play();
        }
        if open {
            (self.welcome, self.intro) = (false, None);
            self.open_tab(Tab::Notes);
        }
    }

    /// Песня ушла в другой паттерн: пианоролл переходит за ней, если показывал звучащее место
    /// и человек сам не взялся за ноты.
    pub fn follow_song(&mut self) {
        if !(self.tab == Tab::Notes && self.song_mode && self.playing()) || self.roll.hands || !self.roll.selected.is_empty() {
            self.roll.along = false;
            return;
        }
        if self.local_pos().is_some() {
            self.roll.along = true;
            return;
        }
        let Some(id) = self.p.tracks.get(self.sel).map(|t| t.id).filter(|_| self.roll.along) else { return };
        let bar = self.pos() / self.p.bar() as f64;
        let here = |x: &Part| x.clips.iter().any(|c| bar >= c.bar as f64 && bar < (c.bar + c.len) as f64);
        let next = self.p.parts.iter().position(|x| !x.mute && here(x) && x.notes.get(&id).is_some_and(|n| !n.is_empty()));
        if let Some(i) = next {
            self.pick_part(i);
            (self.roll.scroll, self.roll.glide, self.roll.heard) = (Some(0.0), None, true);
        }
    }
}

pub fn stem(f: &Path) -> String {
    f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn tests() -> Vec<(bool, String)> {
    let mut v = vec![];
    for (key, name, _) in styles::START {
        let p = styles::start(key);
        let x = Intro::of(&p, name.into(), "", false);
        let last = x.dashes.iter().map(|d| d.to).fold(0.0, f32::max);
        let count: usize = p.parts.iter().map(|q| q.notes.values().map(Vec::len).sum::<usize>() * q.clips.len()).sum();
        let ok = x.dashes.len() >= 200 && x.dashes.len() <= count && last <= x.secs + 0.01 && last > x.secs * 0.8 && x.keys.0 < x.keys.1;
        v.push((ok, format!("Стартовая пьеса «{name}»: на картинке {} нот из {count}, {last:.0} с из {:.0}", x.dashes.len(), x.secs)));
    }
    // Настройки прежних версий, где о стартовом экране ещё ничего не было.
    let old = serde_json::from_str::<Settings>(r#"{"dark":true,"zoom":1.0,"tour_done":false}"#);
    v.push((old.is_ok_and(|s| s.start.is_empty() && s.start_file.is_none()), "Старые настройки открываются".into()));

    v
}
