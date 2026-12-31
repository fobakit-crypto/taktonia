//! Режим Advanced: всё на одном экране. Слева браузер звуков, в центре два дока, справа инспектор.
//! Окна и клавиши расставлены так, как привыкли пользователи FL Studio: F5 – F9.
use super::beats::{GAP, RULER};
use super::mixer::db_text;
use super::*;
use std::collections::BTreeSet;

/// Номер канала, на котором браузер показывает звуки. В проект он не попадает.
pub const AUDITION: u32 = u32::MAX;
const BROWSER_W: f32 = 212.0;
const SIDE_W: f32 = 304.0;
const RACK_HEAD: f32 = 222.0;
const SLIM: f32 = 66.0;
const BANDS: usize = 36;

pub struct Pro {
    top: Tab,
    low: Tab,
    /// Вкладка, которую экран уже показал. Если `App::tab` другая, её надо открыть.
    seen: Tab,
    split: f32,
    /// Развёрнут верхний док, нижний или никакой.
    big: Option<bool>,
    browser: bool,
    /// Инспектор показывает эффекты, а не канал.
    effects: bool,
    open: BTreeSet<usize>,
    find: String,
    /// Что рисуется под сеткой и под нотами.
    pub lane: usize,
    /// Какие каналы видны: все, ударные, мелодические.
    show: usize,
    graph: bool,
    peak: [f32; 2],
    peak_at: Instant,
    pub bus: [f32; BUSES],
    pub group: [f32; GROUPS],
    pub lr: Vec<[f32; 2]>,
    bands: [f32; BANDS],
    pub audition: Option<Instrument>,
}

impl Default for Pro {
    fn default() -> Self {
        Self {
            top: Tab::Song,
            low: Tab::Beats,
            seen: Tab::Beats,
            split: 0.5,
            big: None,
            browser: true,
            effects: false,
            open: BTreeSet::new(),
            find: String::new(),
            lane: 0,
            show: 0,
            graph: true,
            peak: [0.0; 2],
            peak_at: Instant::now(),
            bus: [0.0; BUSES],
            group: [0.0; GROUPS],
            lr: vec![[0.0; 2]; MAX_METERS],
            bands: [0.0; BANDS],
            audition: None,
        }
    }
}

fn db(v: f32) -> String {
    if v < 1e-4 { "-∞".into() } else { format!("{:.1}", 20.0 * v.log10()) }
}

/// Спектр последних 1024 отсчётов, полосы от 40 Гц до 18 кГц.
fn spectrum(x: &[f32], sr: f32) -> [f32; BANDS] {
    const N: usize = 1024;
    let (mut re, mut im) = ([0.0f32; N], [0.0f32; N]);
    for i in 0..N {
        let w = 0.5 - 0.5 * (i as f32 / N as f32 * std::f32::consts::TAU).cos();
        re[(i as u32).reverse_bits() as usize >> 22] = x[i] * w;
    }
    let mut size = 2;
    while size <= N {
        let step = -std::f32::consts::TAU / size as f32;
        for k in 0..size / 2 {
            let (s, c) = (step * k as f32).sin_cos();
            for i in (k..N).step_by(size) {
                let j = i + size / 2;
                let (a, b) = (re[j] * c - im[j] * s, re[j] * s + im[j] * c);
                (re[j], im[j]) = (re[i] - a, im[i] - b);
                (re[i], im[i]) = (re[i] + a, im[i] + b);
            }
        }
        size *= 2;
    }
    let edge = |k: usize| (40.0 * (18000.0f32 / 40.0).powf(k as f32 / BANDS as f32) / sr * N as f32).max(1.0);
    std::array::from_fn(|b| {
        let (lo, hi) = (edge(b), edge(b + 1));
        let top = (lo as usize..=(hi.ceil() as usize).min(N / 2 - 1)).map(|i| re[i].hypot(im[i])).fold(0.0, f32::max) * 4.0 / N as f32;
        // Высокие частоты в музыке слабее, поэтому шкала наклонена на 3 дБ на октаву.
        let tilt = (lo * sr / N as f32 / 1000.0).log2() * 3.0;
        ((20.0 * top.max(1e-6).log10() + tilt + 60.0) / 60.0).clamp(0.0, 1.0)
    })
}

/// Звуки одного раздела каталога: подзаголовок, имя и сам инструмент.
fn entries(page: usize, kit: f32) -> Vec<(&'static str, &'static str, Instrument)> {
    match page {
        catalog::DRUM_PAGE => DRUM_ORDER.iter().map(|d| ("", DRUMS[*d], styles::hit(*d as f32, kit))).collect(),
        catalog::SYNTH_PAGE => catalog::SYNTHS.iter().flat_map(|k| k.presets().iter().map(|x| (k.title(), x.0, styles::preset(*k, x.0)))).collect(),
        catalog::OWN_PAGE | catalog::PLUG_PAGE => vec![],
        k => catalog::FAMILIES[k].sounds.iter().map(|s| ("", s.name, s.make())).collect(),
    }
}

impl App {
    // ---------- Переключатель и клавиши ----------

    pub fn switch_w(&self, ui: &Ui) -> f32 {
        let w = |s: &str| ui.painter().layout_no_wrap(tr(s).into(), font(13.5), Color32::WHITE).size().x + 20.0;
        w("Basic") + w("Advanced") + 8.0
    }

    pub fn mode_switch(&mut self, ui: &mut Ui) {
        let th = self.th();
        let items = [
            ("Basic", "One page at a time, with only what you need to make a track"),
            ("Advanced", "Everything on one screen, laid out like FL Studio: browser, playlist, channel rack, piano roll, mixer"),
        ];
        // Группа кнопок рисуется слева направо, даже если строка идёт справа.
        if let Some(i) = seg(ui, &th, self.set.advanced as usize, &items) {
            self.set_advanced(i == 1);
        }
    }

    pub fn set_advanced(&mut self, on: bool) {
        if self.set.advanced == on {
            return;
        }
        self.set.advanced = on;
        self.save_settings();
        self.roll.center = true;
        self.pro.audition = None;
        self.sent = None;
        if on {
            self.pro.seen = if self.tab == Tab::Beats { Tab::Song } else { Tab::Beats };
        }
    }

    /// Клавиши Advanced. Возвращает true, если клавиша занята.
    pub fn pro_key(&mut self, k: Key, m: Modifiers) -> bool {
        use edit::Op;
        let op = match k {
            Key::Q if m.command => Some(Op::Quantize),
            Key::L if m.command => Some(Op::Legato),
            Key::U if m.command => Some(Op::Chop),
            Key::G if m.command => Some(Op::Glue),
            Key::S if m.alt => Some(Op::Strum),
            Key::A if m.alt => Some(Op::Arpeggiate),
            Key::H if m.alt => Some(Op::Humanize),
            Key::R if m.alt => Some(Op::Random),
            Key::M if m.alt => Some(Op::Mute),
            Key::Y if m.alt => Some(Op::FlipPitch),
            _ => None,
        };
        // Правка нот одинакова в обоих режимах, лишь бы ноты были на экране.
        if let Some(op) = op.filter(|_| self.set.advanced || self.tab == Tab::Notes) {
            self.roll_op(op);
            return true;
        }
        if !self.set.advanced {
            return false;
        }
        match k {
            _ if m.command || m.alt => return false,
            Key::F5 => return self.show_tab(Tab::Song),
            Key::F6 => return self.show_tab(Tab::Beats),
            Key::F7 => return self.show_tab(Tab::Notes),
            Key::F9 => return self.show_tab(Tab::Mixer),
            Key::F8 => {
                self.pro.browser = !self.pro.browser;
                return true;
            }
            // Клавиши страниц из Basic здесь ничего не значат.
            Key::F1 | Key::F2 | Key::F3 | Key::F4 => return true,
            Key::Plus | Key::Equals => return self.step_part(1),
            Key::Minus => return self.step_part(-1),
            _ => return false,
        }
    }

    fn show_tab(&mut self, t: Tab) -> bool {
        self.open_tab(t);
        // Окно уже могло быть открыто, но спрятано за развёрнутым соседом.
        self.pro.seen = Tab::Sound;
        true
    }

    fn step_part(&mut self, d: i32) -> bool {
        let n = self.p.parts.len() as i32;
        self.pick_part((self.part as i32 + d).rem_euclid(n) as usize);
        true
    }

    /// Остальная программа открывает страницы через `tab`. Здесь это значит показать нужный док.
    fn route(&mut self) {
        if self.tab == self.pro.seen {
            return;
        }
        match self.tab {
            Tab::Song | Tab::Notes => {
                self.pro.top = self.tab;
                self.pro.big = self.pro.big.filter(|up| *up);
            }
            Tab::Beats | Tab::Mixer => {
                self.pro.low = self.tab;
                self.pro.big = self.pro.big.filter(|up| !*up);
            }
            Tab::Sound => {
                self.pro.effects = false;
                self.tab = if self.pro.seen == Tab::Sound { self.pro.low } else { self.pro.seen };
            }
        }
        self.pro.seen = self.tab;
    }

    // ---------- Строка под транспортом ----------

    pub fn pro_bar(&mut self, ui: &mut Ui) {
        let th = self.th();
        let sw = self.switch_w(ui);
        let bar = ui.max_rect();
        let mut side = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(bar.right() - sw, bar.top()), bar.max)).layout(Layout::right_to_left(Align::Center)));
        self.mode_switch(&mut side);
        let left = Rect::from_min_max(bar.min, pos2(bar.right() - sw - 8.0, bar.bottom()));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(left).layout(Layout::left_to_right(Align::Center)));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 4.0;
        let r = self.window_key(ui, "Browser", "F8", self.pro.browser);
        hint(&r, "All sounds by family. Click plays a sound, double-click adds it");
        if r.clicked() {
            self.pro.browser = !self.pro.browser;
        }
        for (t, name, key, tip) in [
            (Tab::Song, "Playlist", "F5", "The whole track: blocks of patterns and automation"),
            (Tab::Beats, "Channel rack", "F6", "Every instrument with its steps, pan and volume"),
            (Tab::Notes, "Piano roll", "F7", "Notes of the selected channel"),
            (Tab::Mixer, "Mixer", "F9", "Faders, sends, buses and effects"),
        ] {
            let lit = match t {
                Tab::Song | Tab::Notes => self.pro.top == t && self.pro.big != Some(false),
                _ => self.pro.low == t && self.pro.big != Some(true),
            };
            let r = self.window_key(ui, name, key, lit);
            hint(&r, tip);
            if r.clicked() {
                self.show_tab(t);
            }
        }
        ui.add_space(8.0);
        self.part_picker(ui, &th);
        let room = ui.available_width();
        if room > 176.0 {
            let w = if room > 396.0 { 388.0 } else { 172.0 };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.monitor(ui, w));
        }
    }

    fn window_key(&self, ui: &mut Ui, name: &str, key: &str, lit: bool) -> Response {
        let th = self.th();
        let ink = if lit { th.text } else { th.dim };
        let g = ui.painter().layout_no_wrap(tr(name).into(), font(13.0), ink);
        let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 46.0, CTL), Sense::click());
        plate(ui, &th, r, &resp, if lit { th.key } else { th.card }, if lit { mix(th.key, th.text, 0.12) } else { th.line });
        let p = ui.painter();
        let h = g.size().y;
        p.galley(pos2(r.left() + 10.0, r.center().y - h / 2.0), g, ink);
        p.text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, key, font(10.5), th.mute);
        if lit {
            p.hline(r.x_range().shrink(10.0), r.bottom() - 3.0, Stroke::new(1.5, th.lamp));
        }
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, lit, name));
        mark(ui.ctx(), &format!("window {key}"), r);
        resp
    }

    fn part_picker(&mut self, ui: &mut Ui, th: &Th) {
        if icon_btn(ui, th, Icon::Left, 24.0, false, "Previous pattern. Key -").clicked() {
            self.step_part(-1);
        }
        let x = &self.p.parts[self.part];
        let (name, color) = (tr(&x.name).to_string(), col(x.color));
        let (r, resp) = ui.allocate_exact_size(vec2(132.0, CTL), Sense::click());
        plate(ui, th, r, &resp, th.key, th.line);
        let p = ui.painter();
        p.rect_filled(Rect::from_center_size(r.left_center() + vec2(13.0, 0.0), vec2(6.0, 12.0)), 1, color);
        p.text(r.left_center() + vec2(23.0, 0.0), Align2::LEFT_CENTER, fit(p, &name, font(13.0), 100.0), font(13.0), th.text);
        mark(ui.ctx(), "pattern picker", r);
        hint(&resp, "The pattern you are editing. Click to choose another one, right click shows actions");
        Popup::menu(&resp).show(|ui| {
            ui.set_width(200.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                for i in 0..self.p.parts.len() {
                    let bars = self.p.parts[i].bars.to_string();
                    if row(ui, th, None, &self.p.parts[i].name.clone(), &bars, i == self.part).clicked() {
                        self.pick_part(i);
                        ui.close();
                    }
                }
            });
            ui.separator();
            if item(ui, "New pattern") {
                self.acts.push(Act::AddPart);
                ui.close();
            }
        });
        let i = self.part;
        resp.context_menu(|ui| self.part_menu(ui, i));
        if icon_btn(ui, th, Icon::Right, 24.0, false, "Next pattern. Key +").clicked() {
            self.step_part(1);
        }
        if icon_btn(ui, th, Icon::Plus, 24.0, false, "New pattern: another beat, a hook or an ending").clicked() {
            self.acts.push(Act::AddPart);
        }
    }

    /// Приборы: осциллограф, спектр, пики каналов и нагрузка.
    fn monitor(&mut self, ui: &mut Ui, w: f32) {
        let th = self.th();
        let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
        let p = ui.painter_at(r);
        p.rect(r, 4, th.well, Stroke::new(1.0, th.line), StrokeKind::Inside);
        for i in 0..2 {
            if self.pro.peak_at.elapsed() > Duration::from_secs(2) {
                self.pro.peak = [0.0; 2];
                self.pro.peak_at = Instant::now();
            }
            if self.master_m[i] > self.pro.peak[i] {
                self.pro.peak[i] = self.master_m[i];
                self.pro.peak_at = Instant::now();
            }
        }
        let mut x = r.left();
        if w > 300.0 {
            let at = self.shared.scope_w.load(Relaxed) as usize;
            let s: Vec<f32> = (0..SCOPE).map(|k| f32::from_bits(self.shared.scope[(at + k) % SCOPE].load(Relaxed))).collect();
            // Картинка начинается с перехода через ноль, поэтому волна стоит на месте.
            let c = Rect::from_min_size(pos2(x + 6.0, r.top() + 3.0), vec2(92.0, 26.0));
            let zero = (0..SCOPE / 2).find(|k| s[*k] <= 0.0 && s[k + 1] > 0.0).unwrap_or(0);
            let wave = (0..=46).map(|k| pos2(c.left() + k as f32 * 2.0, c.center().y - (s[zero + k * 20] * 1.8).clamp(-1.0, 1.0) * 12.0)).collect();
            p.line(wave, Stroke::new(1.2, th.dim));
            x += 104.0;
            p.vline(x, r.y_range().shrink(6.0), Stroke::new(1.0, th.line));
            let sr = self.out.as_ref().map_or(48000.0, |o| o.sr);
            let now = spectrum(&s[SCOPE - 1024..], sr);
            for (b, v) in now.iter().enumerate() {
                let old = &mut self.pro.bands[b];
                *old = v.max(*old * 0.9);
                let q = pos2(x + 6.0 + b as f32 * 3.0, r.bottom() - 4.0);
                p.rect_filled(Rect::from_min_max(q - vec2(0.0, (*old * 24.0).max(1.0)), q + vec2(2.0, 0.0)), 0, mix(th.key, th.text, 0.2 + 0.5 * *old));
            }
            x += 118.0;
            p.vline(x, r.y_range().shrink(6.0), Stroke::new(1.0, th.line));
        }
        for (i, name) in ["L", "R"].iter().enumerate() {
            let y = r.top() + 10.0 + i as f32 * 12.5;
            let v = self.pro.peak[i];
            p.text(pos2(x + 10.0, y), Align2::LEFT_CENTER, name, font(10.5), th.mute);
            p.text(pos2(x + 62.0, y), Align2::RIGHT_CENTER, db(v), font(11.5), if v > 0.955 { th.bad } else { th.text });
            p.text(pos2(x + 66.0, y), Align2::LEFT_CENTER, tr("dB"), font(10.0), th.mute);
        }
        x += 84.0;
        p.vline(x, r.y_range().shrink(6.0), Stroke::new(1.0, th.line));
        let load = f32::from_bits(self.shared.load.load(Relaxed));
        for (i, (name, v, hot)) in [("CPU", format!("{:.0}%", load * 100.0), load > 0.7), ("Notes", self.shared.voices.load(Relaxed).to_string(), false)].into_iter().enumerate() {
            let y = r.top() + 10.0 + i as f32 * 12.5;
            p.text(pos2(x + 10.0, y), Align2::LEFT_CENTER, fit(&p, tr(name), font(10.5), 44.0), font(10.5), th.mute);
            p.text(pos2(r.right() - 8.0, y), Align2::RIGHT_CENTER, v, font(11.5), if hot { th.bad } else { th.text });
        }
        hint(&resp, "Wave, spectrum, the highest peaks of the last two seconds, processor load and the number of notes sounding now");
    }

    // ---------- Рабочий стол ----------

    pub fn workspace(&mut self, ui: &mut Ui) {
        self.route();
        let all = ui.max_rect();
        let mut mid = all;
        if self.pro.browser {
            let r = Rect::from_min_size(all.min, vec2(BROWSER_W, all.height()));
            self.pane(ui, r, "browser", |a, ui| a.browser(ui));
            mid.min.x = r.right() + 6.0;
        }
        // В узком окне браузер и инспектор не помещаются вместе: место инспектора временно занимает браузер.
        if !self.pro.browser || all.width() > 1080.0 {
            let r = Rect::from_min_max(pos2(all.right() - SIDE_W, all.top()), all.max);
            self.pane(ui, r, "inspector", |a, ui| a.inspector(ui));
            mid.max.x = r.left() - 6.0;
        }
        let h = mid.height();
        let least = 168.0f32.min(h * 0.4);
        let cut = mid.top() + (h * self.pro.split).clamp(least, h - least);
        match self.pro.big {
            Some(up) => self.dock(ui, mid, up),
            None => {
                self.dock(ui, Rect::from_min_max(mid.min, pos2(mid.right(), cut - 3.0)), true);
                self.dock(ui, Rect::from_min_max(pos2(mid.left(), cut + 3.0), mid.max), false);
                let bar = Rect::from_min_max(pos2(mid.left(), cut - 5.0), pos2(mid.right(), cut + 5.0));
                let r = ui.interact(bar, ui.scope_id().with("split"), Sense::click_and_drag());
                if r.hovered() || r.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
                    ui.painter().hline(Rangef::point(mid.center().x).expand(24.0), cut, Stroke::new(2.0, self.th().dim));
                }
                if r.dragged() {
                    self.pro.split = (self.pro.split + r.drag_delta().y / h).clamp(least / h, 1.0 - least / h);
                }
                if r.double_clicked() {
                    self.pro.split = 0.5;
                }
                hint(&r, "Drag to resize the windows, double-click to make them equal");
            }
        }
    }

    fn pane(&mut self, ui: &mut Ui, r: Rect, id: &str, f: impl FnOnce(&mut Self, &mut Ui)) {
        let th = self.th();
        ui.painter().rect(r, 6, th.panel, Stroke::new(1.0, th.line), StrokeKind::Inside);
        let mut c = ui.new_child(UiBuilder::new().id_salt(id).max_rect(r.shrink2(vec2(8.0, 6.0))));
        c.set_clip_rect(r.shrink(1.0).intersect(ui.clip_rect()));
        c.spacing_mut().item_spacing.y = 6.0;
        f(self, &mut c);
    }

    fn dock(&mut self, ui: &mut Ui, r: Rect, up: bool) {
        let th = self.th();
        let tabs = if up { [(Tab::Song, "Playlist"), (Tab::Notes, "Piano roll")] } else { [(Tab::Beats, "Channel rack"), (Tab::Mixer, "Mixer")] };
        let cur = if up { self.pro.top } else { self.pro.low };
        // Щёлкнули по доку: клавиши правки теперь относятся к нему.
        if ui.input(|i| i.pointer.primary_pressed() && i.pointer.interact_pos().is_some_and(|m| r.contains(m))) && self.tab == self.pro.seen {
            (self.tab, self.pro.seen) = (cur, cur);
        }
        let focus = self.tab == cur;
        self.pane(ui, r, if up { "upper" } else { "lower" }, |a, ui| {
            let (h, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
            let mut x = h.left();
            for (t, name) in tabs {
                let g = ui.painter().layout_no_wrap(tr(name).into(), font(13.0), th.text);
                let b = Rect::from_min_size(pos2(x, h.top()), vec2(g.size().x + 16.0, 22.0));
                let q = ui.interact(b, ui.scope_id().with(name), Sense::click());
                let on_ = t == cur;
                let ink = if on_ || q.hovered() { th.text } else { th.mute };
                ui.painter().galley_with_override_text_color(pos2(x + 4.0, h.center().y - g.size().y / 2.0), g, ink);
                if on_ {
                    ui.painter().hline(Rangef::new(b.left() + 4.0, b.right() - 12.0), b.bottom(), Stroke::new(1.5, if focus { th.lamp } else { th.mute }));
                }
                q.widget_info(|| WidgetInfo::selected(Role::Button, true, on_, name));
                mark(ui.ctx(), &format!("dock {name}"), b);
                if q.clicked() {
                    a.open_tab(t);
                }
                x = b.right() + 4.0;
            }
            let b = Rect::from_center_size(h.right_center() - vec2(12.0, 0.0), Vec2::splat(22.0));
            let q = ui.interact(b, ui.scope_id().with("full"), Sense::click());
            let on_ = a.pro.big.is_some();
            icon(ui.painter(), Icon::Full, b.center(), if q.hovered() || on_ { th.text } else { th.mute });
            hint(&q, "Fills the whole centre with this window, one more click brings the other one back");
            mark(ui.ctx(), if up { "full upper" } else { "full lower" }, b);
            if q.clicked() {
                a.pro.big = if on_ { None } else { Some(up) };
            }
            let part = tr(&a.p.parts[a.part].name).to_string();
            let about = match cur {
                Tab::Notes => format!("{}, {}", part, a.p.tracks.get(a.sel).map_or("", |t| tr(&t.name))),
                Tab::Beats => part,
                Tab::Mixer => a.strip_name(a.strip),
                _ => {
                    let sec = a.song_secs();
                    format!("{}:{:02}", sec as u32 / 60, sec as u32 % 60)
                }
            };
            let p = ui.painter();
            p.text(pos2(b.left() - 8.0, h.center().y), Align2::RIGHT_CENTER, fit(p, &about, font(12.0), (b.left() - x - 16.0).max(20.0)), font(12.0), th.mute);
            match cur {
                Tab::Song => a.song_tab(ui),
                Tab::Notes => a.notes_tab(ui),
                Tab::Mixer => a.desk(ui),
                _ => a.rack(ui),
            }
        });
    }

    // ---------- Браузер ----------

    fn browser(&mut self, ui: &mut Ui) {
        let th = self.th();
        let w = ui.available_width();
        let e = ui.add(TextEdit::singleline(&mut self.pro.find).hint_text(tr("Search sounds")).font(font(13.0)).desired_width(w - 10.0));
        mark(ui.ctx(), "Search sounds", e.rect);
        let q = self.pro.find.trim().to_lowercase();
        ScrollArea::vertical().id_salt("tree").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut found = 0;
            for k in 0..catalog::PAGES {
                let (name, about, pic_) = catalog::page(k);
                if !q.is_empty() {
                    for (_, sound, inst) in entries(k, self.kit) {
                        if sound.to_lowercase().contains(&q) || tr(sound).to_lowercase().contains(&q) || tr(name).to_lowercase().contains(&q) {
                            self.browser_row(ui, sound, inst, Some(pic_));
                            found += 1;
                        }
                    }
                    continue;
                }
                let open = self.pro.open.contains(&k);
                let r = row(ui, &th, Some(pic_), name, " ", false);
                let at = r.rect.right_center() - vec2(12.0, 0.0);
                icon(ui.painter(), if open { Icon::Down } else { Icon::Right }, at, th.mute);
                hint(&r, about);
                if r.clicked() {
                    if k == catalog::OWN_PAGE {
                        self.pick_wav(None);
                    } else if !self.pro.open.remove(&k) {
                        self.pro.open.insert(k);
                    }
                }
                if !open {
                    continue;
                }
                if k == catalog::PLUG_PAGE {
                    if let Some(v) = self.plug_rows(ui, true, None) {
                        let name = v.name.clone();
                        self.acts.push(Act::AddTrack(Instrument::plugin(v), name));
                    }
                }
                if k == catalog::DRUM_PAGE {
                    let names = [(KITS[0], "A natural kit recorded in a room"), (KITS[1], "Dry and tight drums for songs"), (KITS[2], "Synthesized drums for electronic music")];
                    if let Some(k) = seg(ui, &th, self.kit.round() as usize, &names) {
                        self.kit = k as f32;
                    }
                    ui.add_space(4.0);
                }
                let mut group = "";
                for (g, sound, inst) in entries(k, self.kit) {
                    if g != group {
                        group = g;
                        menu_head(ui, &th, g);
                    }
                    self.browser_row(ui, sound, inst, None);
                }
                ui.add_space(4.0);
            }
            if !q.is_empty() && found == 0 {
                ui.add_space(8.0);
                label(ui, "Nothing found", 13.0, th.mute);
            }
        });
    }

    fn browser_row(&mut self, ui: &mut Ui, name: &'static str, inst: Instrument, pic_: Option<catalog::Pic>) {
        let th = self.th();
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
        let now = self.pro.audition.as_ref() == Some(&inst);
        let plus = Rect::from_center_size(r.right_center() - vec2(12.0, 0.0), Vec2::splat(20.0));
        let add = ui.interact(plus, resp.id.with("add"), Sense::click());
        let hot = resp.hovered() || add.hovered();
        let p = ui.painter();
        if now || hot {
            p.rect_filled(r, 4, if now { th.key } else { mix(th.card, th.key, 0.5) });
        }
        let ink = if now || hot { th.text } else { th.dim };
        let x = r.left() + if let Some(k) = pic_ {
            pic(p, k, r.left_center() + vec2(17.0, 0.0), 7.0, ink);
            34.0
        } else {
            36.0
        };
        p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, fit(p, tr(name), font(13.0), r.right() - x - 26.0), font(13.0), ink);
        if hot {
            icon(p, Icon::Plus, plus.center(), if add.hovered() { th.text } else { th.mute });
        } else if inst.patch().is_some_and(|id| library::loading(&id)) {
            p.text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, "…", font(13.0), th.mute);
        }
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, now, name));
        mark(ui.ctx(), &format!("sound {name}"), r);
        hint(&resp, "Click plays the sound, double-click adds a channel, right click shows more");
        hint(&add, "Adds a channel with this sound");
        let act = Act::AddTrack(inst.clone(), name.into());
        if add.clicked() || resp.double_clicked() {
            self.acts.push(act);
        } else if resp.clicked() {
            self.pro.audition = Some(inst.clone());
            self.sent = None;
            let ms = if inst.kind == InstKind::Real { 1100 } else { 350 };
            self.play_id(AUDITION, inst.patch(), inst.home_key(), 0.8, ms);
        }
        resp.context_menu(|ui| {
            ui.set_width(250.0);
            if item(ui, "Add as a new channel") {
                self.acts.push(Act::AddTrack(inst.clone(), name.into()));
                ui.close();
            }
            if self.sel < self.p.tracks.len() && item(ui, &t!("Load into {}", tr(&self.p.tracks[self.sel].name))) {
                self.set_sound(self.sel, inst.clone());
                ui.close();
            }
        });
    }

    // ---------- Каналы ----------

    fn rack(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            self.part_length(ui);
            let tips = [("All", "Shows every channel"), ("Drums", "Shows only drums and samples"), ("Melodic", "Shows only channels with notes")];
            if let Some(i) = seg(ui, &th, self.pro.show, &tips) {
                self.pro.show = i;
            }
            let r = btn(ui, &th, "Steps", Look::Menu);
            hint(&r, "Fills, shifts and varies the steps of the selected channel");
            Popup::menu(&r).show(|ui| self.steps_menu(ui));
            let r = btn(ui, &th, "Graph", Look::Lamp(self.pro.graph));
            hint(&r, "Shows velocity, pan, pitch and shift of every hit under the steps");
            if r.clicked() {
                self.pro.graph = !self.pro.graph;
            }
            self.add_button(ui);
        });
        let show = self.pro.show;
        let list: Vec<usize> = (0..self.p.tracks.len()).filter(|i| show == 0 || self.is_step(*i) == (show == 1)).collect();
        let graph = if self.pro.graph && ui.available_height() > 160.0 { 76.0 } else { 0.0 };
        let room = ui.available_height() - graph - if graph > 0.0 { 6.0 } else { 0.0 };
        ScrollArea::vertical().id_salt("rack").max_height(room).auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, GAP);
                ui.vertical(|ui| {
                    ui.set_width(RACK_HEAD);
                    ui.add_space(RULER - GAP);
                    for &i in &list {
                        let (r, _) = ui.allocate_exact_size(vec2(RACK_HEAD, 28.0), Sense::hover());
                        self.channel_head(ui, i, r);
                    }
                });
                let w = ui.available_width();
                ScrollArea::horizontal().id_salt("steps").auto_shrink([false, true]).show(ui, |ui| self.grid(ui, 28.0, w, &list));
            });
        });
        if graph > 0.0 {
            self.velocity(ui, graph, RACK_HEAD);
        }
    }

    /// Строка канала: лампа, панорама, громкость и кнопка с именем, как в стойке каналов.
    fn channel_head(&mut self, ui: &mut Ui, i: usize, rect: Rect) {
        let th = self.th();
        let id = ui.scope_id().with(("ch", i));
        let y = rect.center().y;
        let live = self.p.heard(&self.p.tracks[i], self.p.any_solo());
        let t = &mut self.p.tracks[i];
        // Лампа: левый щелчок выключает канал, правый оставляет его одного.
        let b = Rect::from_center_size(pos2(rect.left() + 9.0, y), vec2(18.0, 26.0));
        let r = ui.interact(b, id.with("on"), Sense::click());

        ui.painter().rect(Rect::from_center_size(b.center(), vec2(8.0, 14.0)), 2, if live { th.lamp } else { mix(th.key, th.well, 0.4) }, Stroke::new(1.0, if r.hovered() { th.dim } else { th.line }), StrokeKind::Inside);
        mark(ui.ctx(), &format!("lamp {i}"), b);
        hint(&r, "Click turns the channel on or off, right click leaves only this one");
        if r.clicked() {
            t.mute = !t.mute;
        }
        if r.secondary_clicked() {
            t.solo = !t.solo;
        }
        let mut pan = t.pan * 0.5 + 0.5;
        let r = tiny(ui, &th, id.with("pan"), pos2(rect.left() + 32.0, y), 11.0, &mut pan, 0.5, 0.5);
        t.pan = pan * 2.0 - 1.0;
        let side = if t.pan == 0.0 { tr("centre").to_string() } else { t!(if t.pan < 0.0 { "{}% left" } else { "{}% right" }, format!("{:.0}", t.pan.abs() * 100.0)) };
        hint(&r, t!("Pan: {}. Double-click to centre", side));
        let r = tiny(ui, &th, id.with("vol"), pos2(rect.left() + 58.0, y), 11.0, &mut t.vol, 0.0, 0.75);
        hint(&r, t!("Volume: {} dB. Double-click to reset, hold Shift for fine moves", db_text(t.vol)));

        let b = Rect::from_min_max(pos2(rect.left() + 74.0, rect.top()), rect.max);
        let r = ui.interact(b, id.with("name"), Sense::click());
        let t = &self.p.tracks[i];
        let p = ui.painter_at(b);
        plaque(&p, &th, b, col(t.color), self.sel == i, r.hovered());
        let ink = if live { th.text } else { th.mute };
        if !self.snow(&p, i, b.left_center() + vec2(22.0, 0.0)) {
            pic(&p, catalog::pic(&t.inst), b.left_center() + vec2(22.0, 0.0), 7.0, if live { th.dim } else { th.mute });
        }
        // Справа мелкие метки: солo, сайдчейн, посылы, арпеджиатор.
        let tags: String = [(t.solo, "S"), (t.duck != 0, "↓"), (t.ch[ch::SEND] > 0.0 || t.ch[ch::SEND + 1] > 0.0, "→"), (t.ch[ch::ARP] > 0.5, "♪")].iter().filter(|x| x.0).map(|x| x.1).collect();
        let w = p.text(b.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, &tags, font(11.0), th.mute).width();
        p.text(b.left_center() + vec2(36.0, 0.0), Align2::LEFT_CENTER, fit(&p, tr(&t.name), font(13.0), b.width() - 48.0 - w), font(13.0), ink);
        let lv = self.meters.get(i).copied().unwrap_or(0.0).min(1.0).sqrt();
        if lv > 0.02 {
            p.hline(Rangef::new(b.left() + 36.0, b.left() + 36.0 + (b.width() - 46.0) * lv), b.bottom() - 3.0, Stroke::new(1.5, if lv > 0.97 { th.bad } else { th.dim }));
        }
        mark(ui.ctx(), &format!("channel {i}"), b);
        hint(&r, "Click selects the channel and plays it, double-click opens its notes, right click shows actions");
        if r.clicked() {
            self.pick_track(i);
            self.pro.effects = false;
            let k = self.p.tracks[i].inst.home_key();
            self.preview(i, k, 0.85);
        }
        if r.double_clicked() {
            self.pick_track(i);
            self.tab = Tab::Notes;
        }
        r.context_menu(|ui| self.track_menu(ui, i));
    }

    fn steps_menu(&mut self, ui: &mut Ui) {
        ui.set_width(230.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        let Some(id) = self.p.tracks.get(self.sel).map(|t| t.id) else { return };
        let (end, bar, beat) = (self.p.parts[self.part].ticks(self.p.bar()), self.p.bar(), self.p.meter().beat());
        let mut set: Option<Vec<Note>> = None;
        if self.is_step(self.sel) {
            for (name, step) in [("Fill every step", 1), ("Fill every 2 steps", 2), ("Fill every 4 steps", 4), ("Fill every 8 steps", 8)] {
                if item(ui, name) {
                    let hit = |t: u32| Note { t, len: STEP, key: 60, vel: if t % beat == 0 { 0.95 } else { 0.78 }, ..Note::default() };
                    set = Some((0..end).step_by((step * STEP) as usize).map(hit).collect());
                }
            }
            ui.separator();
        }
        let now = self.p.parts[self.part].notes.get(&id).cloned().unwrap_or_default();
        for (name, d) in [("Shift left", end - STEP), ("Shift right", STEP)] {
            if item(ui, name) {
                set = Some(now.iter().map(|n| Note { t: (n.t + d) % end, len: n.len.min(end - (n.t + d) % end), ..*n }).collect());
            }
        }
        for (name, op) in [("Random velocity", edit::Op::Random), ("Humanize", edit::Op::Humanize)] {
            if item(ui, name) {
                let mut v = now.clone();
                let all: Vec<usize> = (0..v.len()).collect();
                edit::apply(op, &mut v, &all, STEP, end, bar, &mut self.rng);
                set = Some(v);
            }
        }
        ui.separator();
        if item(ui, "Reset pan, pitch and shift") {
            set = Some(now.iter().map(|n| Note { t: n.t / STEP * STEP, pan: 0.0, bend: 0.0, ..*n }).collect());
        }
        if item(ui, "Clear channel") {
            set = Some(vec![]);
        }
        if let Some(v) = set {
            self.p.parts[self.part].notes.insert(id, v);
            self.roll.selected.clear();
            ui.close();
        }
    }

    // ---------- Микшер ----------

    fn desk(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.horizontal(|ui| {
            let r = btn(ui, &th, "Auto mix", Look::Key);
            hint(&r, "Listens to every track and sets the levels so that all of them are heard");
            if r.clicked() {
                self.auto_mix();
            }
            let r = btn(ui, &th, "Clear mute and solo", Look::Key);
            hint(&r, "Turns every track back on");
            if r.clicked() {
                self.unmute_all();
            }
            self.drums_button(ui);
        });
        let h = ui.available_height() - 2.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let w = (ui.available_width() - (SLIM + 3.0) * (BUSES + 1) as f32 - 12.0).max(SLIM);
            ui.allocate_ui(vec2(w, h), |ui| {
                ScrollArea::horizontal().id_salt("desk").auto_shrink([false, false]).max_height(h).show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for s in self.strips() {
                            self.slim(ui, s, h - 10.0);
                        }
                    });
                });
            });
            ui.add_space(6.0);
            for b in 0..self.p.buses.len() {
                self.slim(ui, Strip::Bus(b), h - 10.0);
            }
            self.slim(ui, Strip::Master, h - 10.0);
        });
    }

    /// Узкая полоса микшера: пик, фейдер со стерео-уровнем, панорама, посылы и клавиши.
    fn slim(&mut self, ui: &mut Ui, s: Strip, h: f32) {
        let th = self.th();
        let (rect, _) = ui.allocate_exact_size(vec2(SLIM, h), Sense::hover());
        let id = ui.scope_id().with(("slim", s));
        let bg = ui.interact(rect, id, Sense::click());
        let (color, head, mut vol, lv) = match s {
            Strip::Track(i) => (col(self.p.tracks[i].color), (i + 1).to_string(), self.p.tracks[i].vol, self.pro.lr.get(i).copied().unwrap_or_default()),
            Strip::Group(g) => (col(self.p.groups[g].color), format!("×{}", self.members(g).len()), self.p.groups[g].vol, [self.pro.group[g % GROUPS]; 2]),
            Strip::Bus(b) => (th.dim, ["A", "B"][b % 2].to_string(), self.p.buses[b].vol, [self.pro.bus[b]; 2]),
            Strip::Master => (th.lamp, String::new(), self.p.master_vol, self.master_m),
        };
        let chosen = self.strip == s;
        let p = ui.painter_at(rect);
        p.rect(rect, 5, if chosen { mix(th.card, th.key, 0.6) } else { th.card }, Stroke::new(1.0, if chosen { mix(th.key, th.text, 0.3) } else { th.line }), StrokeKind::Inside);
        p.hline(rect.x_range().shrink(5.0), rect.top() + 3.0, Stroke::new(3.0, color));
        mark(ui.ctx(), &format!("strip {s:?}"), Rect::from_min_size(rect.min, vec2(SLIM, 24.0)));
        hint(&bg, "Click shows the effects of this strip on the right");
        if bg.clicked() {
            if let Strip::Track(i) = s {
                self.pick_track(i);
            }
            self.strip = s;
            self.pro.effects = true;
        }
        if self.has_menu(s) {
            bg.context_menu(|ui| self.strip_menu(ui, s));
        }
        let num = p.text(pos2(rect.left() + 8.0, rect.top() + 14.0), Align2::LEFT_CENTER, head, font(10.5), th.mute);
        if let Strip::Track(i) = s {
            self.snow(&p, i, pos2(num.right() + 9.0, num.center().y));
        }
        // Пик держится две секунды, чтобы его успели прочесть.
        let time = ui.input(|i| i.time);
        let now = lv[0].max(lv[1]);
        let (mut top, mut at) = ui.data(|d| d.get_temp::<(f32, f64)>(id.with("pk"))).unwrap_or((0.0, 0.0));
        if now > top || time - at > 2.0 {
            (top, at) = (now, time);
            ui.data_mut(|d| d.insert_temp(id.with("pk"), (top, at)));
        }
        p.text(pos2(rect.right() - 7.0, rect.top() + 14.0), Align2::RIGHT_CENTER, db(top), font(10.5), if top > 1.0 { th.bad } else { th.dim });

        // Снизу вверх: имя, клавиши, ручки. Фейдеру достаётся остальное.
        let name = Rect::from_min_max(pos2(rect.left() + 4.0, rect.bottom() - 22.0), rect.max - vec2(4.0, 4.0));
        p.rect_filled(name, 3, if matches!(s, Strip::Group(_)) { mix(th.well, color, 0.3) } else { th.well });
        self.group_line(ui, s, rect, 3.0);
        p.text(name.center(), Align2::CENTER_CENTER, fit(&p, &self.strip_name(s), font(11.0), name.width() - 6.0), font(11.0), th.text);
        let keys = name.top() - 23.0;
        let knobs = keys - 30.0;
        let key = |k: usize, n: usize| {
            let w = (SLIM - 8.0 - 2.0 * (n - 1) as f32) / n as f32;
            Rect::from_min_size(pos2(rect.left() + 4.0 + k as f32 * (w + 2.0), keys), vec2(w, 19.0))
        };
        match s {
            Strip::Track(i) => {
                let t = &self.p.tracks[i];
                let (m, so, duck) = (t.mute, t.solo, t.duck != 0);
                if mini(ui, &th, key(0, 3), id.with("m"), "M", m.then_some(th.bad), "Mute: silences this track") {
                    self.p.tracks[i].mute = !m;
                }
                if mini(ui, &th, key(1, 3), id.with("s"), "S", so.then_some(th.lamp), "Solo: only this track is heard") {
                    self.p.tracks[i].solo = !so;
                }
                let r = ui.interact(key(2, 3), id.with("d"), Sense::click());
                if mini(ui, &th, key(2, 3), id.with("dk"), "↓", duck.then_some(mix(th.key, th.text, 0.3)), "Sidechain: this track dips under another one. Click to choose which") {
                    ui.data_mut(|d| d.insert_temp(id.with("open"), true));
                }
                let _ = r;
                let open = ui.data_mut(|d| d.remove_temp::<bool>(id.with("open"))).unwrap_or(false);
                Popup::from_response(&bg).id(id.with("menu")).open_memory(open.then_some(SetOpenCommand::Bool(true))).at_position(key(2, 3).left_bottom()).show(|ui| self.duck_menu(ui, i));

                let t = &mut self.p.tracks[i];
                let at = |k: usize| pos2(rect.left() + 13.0 + k as f32 * 20.0, knobs + 11.0);
                let mut pan = t.pan * 0.5 + 0.5;
                let r = tiny(ui, &th, id.with("pan"), at(0), 10.0, &mut pan, 0.5, 0.5);
                t.pan = pan * 2.0 - 1.0;
                hint(&r, t!("Pan: {}. Double-click to centre", if t.pan == 0.0 { tr("centre").to_string() } else { format!("{:+.0}%", t.pan * 100.0) }));
                for b in 0..BUSES {
                    let v = &mut t.ch[ch::SEND + b];
                    let r = tiny(ui, &th, id.with(("send", b)), at(b + 1), 10.0, v, 0.0, 0.0);
                    mark(ui.ctx(), &format!("send {b} {i}"), r.rect);
                    hint(&r, t!(["Send A: {}% to the first bus", "Send B: {}% to the second bus"][b % 2], format!("{:.0}", *v * 100.0)));
                }
                for (k, c) in ["", "A", "B"].iter().enumerate() {
                    p.text(at(k) + vec2(0.0, 14.0), Align2::CENTER_CENTER, c, font(8.5), th.mute);
                }
            }
            Strip::Group(i) => {
                let hidden = self.folded.contains(&self.p.groups[i].id);
                let g = &mut self.p.groups[i];
                if mini(ui, &th, key(0, 3), id.with("m"), "M", g.mute.then_some(th.bad), "Mute: silences the whole group") {
                    g.mute = !g.mute;
                }
                if mini(ui, &th, key(1, 3), id.with("s"), "S", g.solo.then_some(th.lamp), "Solo: only this group is heard") {
                    g.solo = !g.solo;
                }
                let tip = if hidden { "Show the tracks of this group" } else { "Hide the tracks of this group" };
                if mini(ui, &th, key(2, 3), id.with("f"), "", None, tip) {
                    self.fold(i);
                }
                icon(&p, if hidden { Icon::Right } else { Icon::Left }, key(2, 3).center(), th.dim);
                mark(ui.ctx(), &format!("fold {i}"), key(2, 3));
                p.text(pos2(rect.center().x, knobs + 12.0), Align2::CENTER_CENTER, tr("Group"), font(11.0), th.mute);
            }
            Strip::Bus(b) => {
                let m = self.p.buses[b].mute;
                if mini(ui, &th, key(0, 1), id.with("m"), "M", m.then_some(th.bad), "Mute: silences this track") {
                    self.p.buses[b].mute = !m;
                }
                p.text(pos2(rect.center().x, knobs + 12.0), Align2::CENTER_CENTER, tr("Bus"), font(11.0), th.mute);
            }
            Strip::Master => {
                if self.clip_lit() {
                    p.text(pos2(rect.center().x, knobs + 12.0), Align2::CENTER_CENTER, tr("Clip"), font(11.0), th.bad);
                }
                p.text(key(0, 1).center(), Align2::CENTER_CENTER, format!("{} {}", db_text(vol), tr("dB")), font(11.0), th.dim);
            }
        }

        let run = Rect::from_min_max(pos2(rect.left() + 22.0, rect.top() + 36.0), pos2(rect.left() + 38.0, knobs - 18.0));
        if run.height() > 24.0 {
            let y = |v: f32| run.bottom() - v.clamp(0.0, 1.0) * run.height();
            for (v, zero) in [(1.0, false), (0.8944, true), (0.6332, false), (0.4483, false), (0.2247, false), (0.0, false)] {
                p.hline(Rangef::new(rect.left() + 8.0, rect.left() + 14.0), y(v), Stroke::new(1.0, if zero { th.text } else { th.mute }));
            }
            p.rect_filled(Rect::from_center_size(run.center() - vec2(4.0, 0.0), vec2(3.0, run.height() + 6.0)), 1, th.well);
            let r = ui.interact(Rect::from_x_y_ranges(Rangef::new(rect.left() + 6.0, rect.left() + 42.0), run.y_range().expand(12.0)), id.with("vol"), Sense::click_and_drag());
            if r.dragged_by(PointerButton::Primary) {
                let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
                vol = (vol - r.drag_delta().y / run.height() * fine).clamp(0.0, 1.0);
            }
            if r.hovered() {
                let d = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta).y);
                vol = (vol + d / 2500.0).clamp(0.0, 1.0);
            }
            let (usual, target) = self.strip_target(s);
            if r.double_clicked() {
                vol = usual;
            }
            slim_cap(&p, pos2(run.center().x - 4.0, y(vol)), r.hovered() || r.dragged());
            hint(&r, t!("Volume: {} dB. Double-click to reset, hold Shift for fine moves", db_text(vol)));
            if let Some(t) = target {
                r.context_menu(|ui| {
                    if item(ui, "Automate") {
                        self.acts.push(Act::Automate(t));
                        ui.close();
                    }
                });
            }
            p.rect_filled(Rect::from_x_y_ranges(Rangef::new(rect.left() + 44.0, rect.left() + 60.0), run.y_range().expand(6.0)), 2, th.well);
            for (k, lv) in lv.iter().enumerate() {
                let x = rect.left() + 46.0 + k as f32 * 7.0;
                ladder(&p, &th, Rect::from_x_y_ranges(Rangef::new(x, x + 5.0), run.y_range().expand(4.0)), *lv);
            }
        }
        match s {
            Strip::Track(i) => self.p.tracks[i].vol = vol,
            Strip::Group(g) => self.p.groups[g].vol = vol,
            Strip::Bus(b) => self.p.buses[b].vol = vol,
            Strip::Master => self.p.master_vol = vol,
        }
    }

    /// Под какую дорожку приседать.
    fn duck_menu(&mut self, ui: &mut Ui, i: usize) {
        let th = self.th();
        ui.set_width(200.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        menu_head(ui, &th, "Dip under");
        let now = self.p.tracks[i].duck;
        if row(ui, &th, None, "Nothing", "", now == 0).clicked() {
            self.p.tracks[i].duck = 0;
            ui.close();
        }
        ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for k in 0..self.p.tracks.len() {
                let (id, name) = (self.p.tracks[k].id, self.p.tracks[k].name.clone());
                if k != i && row(ui, &th, Some(catalog::pic(&self.p.tracks[k].inst)), &name, "", now == id).clicked() {
                    self.p.tracks[i].duck = id;
                    ui.close();
                }
            }
        });
    }

    // ---------- Инспектор ----------

    fn inspector(&mut self, ui: &mut Ui) {
        let th = self.th();
        let tips = [("Channel", "Sound, tuning, arpeggiator and routing of the selected channel"), ("Effects", "Effects of the strip selected in the mixer")];
        if let Some(i) = seg(ui, &th, self.pro.effects as usize, &tips) {
            self.pro.effects = i == 1;
        }
        if self.pro.effects {
            self.effects_panel(ui);
        } else if self.p.tracks.is_empty() {
            label(ui, "Double-click a sound in the browser to add a channel", 13.0, th.mute);
        } else {
            self.channel_panel(ui);
        }
    }

    fn channel_panel(&mut self, ui: &mut Ui) {
        let th = self.th();
        let i = self.sel;
        let inst = self.p.tracks[i].inst.clone();
        // Имя звука и листание соседних звуков раздела.
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        let p = ui.painter();
        p.rect(r, 4, th.well, Stroke::new(1.0, th.line), StrokeKind::Inside);
        pic(p, catalog::pic(&inst), r.left_center() + vec2(18.0, 0.0), 8.0, th.text);
        let side = if inst.patch().is_some_and(|id| library::loading(&id)) { tr("Loading") } else { catalog::of(&inst).map_or("", |x| x.1.made) };
        let up = if side.is_empty() { 0.0 } else { -6.0 };
        p.text(r.left_center() + vec2(36.0, up), Align2::LEFT_CENTER, fit(p, tr(catalog::title(&inst)), font(13.5), r.width() - 92.0), font(13.5), th.text);
        p.text(r.left_center() + vec2(36.0, 9.0), Align2::LEFT_CENTER, fit(p, side, font(10.5), r.width() - 92.0), font(10.5), th.mute);
        let list = entries(catalog::page_of(&inst), inst.p.get(5).copied().filter(|_| inst.kind == InstKind::Drum).unwrap_or(1.0));
        if !list.is_empty() {
            let title = catalog::title(&inst);
            let now = list.iter().position(|x| x.1 == title).unwrap_or(0);
            for (k, (ic, d, tip)) in [(Icon::Left, list.len() - 1, "Previous sound"), (Icon::Right, 1, "Next sound")].into_iter().enumerate() {
                let b = Rect::from_center_size(r.right_center() - vec2(38.0 - k as f32 * 24.0, 0.0), vec2(22.0, 26.0));
                let q = ui.interact(b, ui.scope_id().with(tip), Sense::click());
                if q.hovered() {
                    ui.painter().rect_filled(b, 3, th.key);
                }
                icon(ui.painter(), ic, b.center(), if q.hovered() { th.text } else { th.dim });
                mark(ui.ctx(), tip, b);
                hint(&q, tip);
                if q.clicked() {
                    self.set_sound(i, list[(now + d) % list.len()].2.clone());
                }
            }
        }
        let i = self.sel;
        ScrollArea::vertical().id_salt("channel").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let (kind, id) = (self.p.tracks[i].inst.kind, self.p.tracks[i].id);
            if kind == InstKind::Sampler {
                self.sampler_card(ui, i);
            }
            if kind == InstKind::Plugin {
                self.plug_card(ui, i, 220.0);
            }
            let tune = |g: &str| g != "Arpeggiator" || !matches!(kind, InstKind::Drum | InstKind::Sampler);
            let mut touched = false;
            for own in [true, false] {
                let defs: &'static [PDef] = if own { kind.defs() } else { &CHANNEL };
                let mut groups: Vec<&str> = vec![];
                for d in defs {
                    if !groups.contains(&d.group) && tune(d.group) {
                        groups.push(d.group);
                    }
                }
                for g in groups {
                    self.section(ui, g);
                    if g == "Sidechain" {
                        let duck = self.p.tracks[i].duck;
                        let name = self.p.tracks.iter().find(|t| t.id == duck).map_or(tr("Nothing").to_string(), |t| tr(&t.name).into());
                        let r = btn(ui, &th, &t!("Dips under: {}", name), Look::Menu);
                        hint(&r, "Every hit of the chosen channel turns this one down for a moment. Usually bass under the kick");
                        Popup::menu(&r).show(|ui| self.duck_menu(ui, i));
                        if self.p.tracks[i].duck == 0 {
                            continue;
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
                        for (k, d) in defs.iter().enumerate().filter(|x| x.1.group == g) {
                            let t = &mut self.p.tracks[i];
                            let v = if own { &mut t.inst.p[k] } else { &mut t.ch[k] };
                            let r = knob_small(ui, &th, d, v);
                            if r.automate {
                                self.acts.push(Act::Automate(if own { Target::Inst(id, k) } else { Target::Chan(id, k) }));
                            }
                            touched |= r.r.drag_stopped() || r.r.clicked();
                        }
                    });
                }
            }
            if touched && !self.playing() {
                self.preview(i, self.demo_key(i), 0.85);
            }
        });
    }

    fn section(&self, ui: &mut Ui, name: &str) {
        let th = self.th();
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let w = ui.painter().text(r.left_center() + vec2(2.0, 0.0), Align2::LEFT_CENTER, tr(name), font(12.0), th.dim).width();
        ui.painter().hline(Rangef::new(r.left() + w + 12.0, r.right()), r.center().y, Stroke::new(1.0, th.line));
    }

    fn effects_panel(&mut self, ui: &mut Ui) {
        let th = self.th();
        let s = self.strip;
        ui.horizontal(|ui| {
            let r = btn(ui, &th, "Add effect", Look::Menu);
            hint(&r, "Adds an effect. Sound passes through them from top to bottom");
            Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.fx_menu(ui, s));
            let name = self.strip_name(s);
            let w = ui.available_width();
            let text = fit(ui.painter(), &name, font(13.5), w - 4.0);
            ui.label(RichText::new(text).font(font(13.5)).color(th.text));
        });
        if !self.fx_clip.is_empty() || !self.fx_mut(s).is_empty() {
            ui.horizontal(|ui| self.fx_keys(ui, s));
        }
        ScrollArea::vertical().id_salt("effects").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let n = self.fx_mut(s).len();
            if n == 0 {
                label(ui, "No effects on this track. Reverb is a good first one, it adds space", 13.0, th.mute);
            }
            let mut acts = vec![];
            for i in 0..n {
                let f = &mut self.fx_mut(s)[i];
                let (kind, uid, mut on_) = (f.kind, f.uid, f.on);
                let name = f.title().to_string();
                let mut p = std::mem::take(&mut f.p);
                let whole = ui.push_id(uid, |ui| {
                    card(&th).inner_margin(Margin::same(6)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let short = if kind == FxKind::Plugin { fit(ui.painter(), &name, font(13.5), ui.available_width() - 124.0) } else { tr(&name).to_string() };
                            let r = btn_raw(ui, &th, &short, &name, Look::Lamp(on_));
                            hint(&r, "Turns the effect on or off, to compare");
                            if r.clicked() {
                                on_ = !on_;
                            }
                            if groups::fx_card_menu(&r) {
                                acts.push(Act::CopyFx(s, i));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_btn(ui, &th, Icon::Cross, 24.0, false, "Remove effect").clicked() {
                                    acts.push(Act::DelFx(s, i));
                                }
                                if i + 1 < n && icon_btn(ui, &th, Icon::Down, 24.0, false, "Move later in the chain").clicked() {
                                    acts.push(Act::MoveFx(s, i, 1));
                                }
                                if i > 0 && icon_btn(ui, &th, Icon::Up, 24.0, false, "Move earlier in the chain").clicked() {
                                    acts.push(Act::MoveFx(s, i, -1));
                                }
                            });
                        });
                        if kind == FxKind::Plugin {
                            return self.plug_fx(ui, uid);
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
                            for (k, d) in kind.defs().iter().enumerate() {
                                if knob_small(ui, &th, d, &mut p[k]).automate {
                                    acts.push(Act::Automate(Target::Fx(uid, k)));
                                }
                            }
                        });
                    });
                });
                if self.plugs.fresh == Some(uid) {
                    self.plugs.fresh = None;
                    ui.scroll_to_rect(whole.response.rect, None);
                }
                let f = &mut self.fx_mut(s)[i];
                (f.p, f.on) = (p, on_);
            }
            self.acts.extend(acts);
        });
    }
}
