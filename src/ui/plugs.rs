//! Плагины в интерфейсе: список, окна, ручки и связь с проектом.
use super::*;
use crate::host;
use crate::plug::{self, Class, Found, Plug, Rack, Scan, Vst};
use crate::window::Win;

#[derive(Default)]
pub struct Plugs {
    pub list: Vec<Found>,
    asked: bool,
    scan: Option<Scan>,
    pub rack: Rack,
    /// Плагины, которые не открылись: что это было и почему.
    broken: HashMap<u32, (Vst, &'static str)>,
    pub wins: Vec<Win>,
    /// Чьё окно открыть, как только плагин загрузится.
    pub show: Option<u32>,
    in_use: plug::InUse,
    /// С этими плагинами программа в прошлый раз упала.
    suspects: Vec<(String, String)>,
    /// Плагины, у которых нет своего окна: их ручки показываем сами.
    bare: std::collections::HashSet<u32>,
    find: String,
    /// В списке эффектов открыты плагины, а не встроенные.
    pub tab: bool,
    /// Только что добавленный эффект: его карточку надо показать.
    pub fresh: Option<u32>,
}

impl Plugs {
    pub fn searching(&self) -> bool {
        self.scan.is_some()
    }
    pub fn broken(&self) -> impl Iterator<Item = (&u32, &'static str)> {
        self.broken.iter().map(|(k, v)| (k, v.1))
    }
}

const ROW: f32 = 26.0;

impl App {
    // ---------- Список ----------

    fn plug_cache() -> PathBuf {
        io::home().join("plugins.json")
    }

    /// Первый раз список собирается, когда его открыли, чтобы не тормозить запуск.
    fn want_plugs(&mut self) {
        if self.plugs.asked {
            return;
        }
        if !self.frozen() {
            self.plugs.list = std::fs::read(Self::plug_cache()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
        }
        self.look_for_plugs(false);
    }

    pub fn look_for_plugs(&mut self, again: bool) {
        self.plugs.asked = true;
        let mut dirs = plug::places();
        dirs.extend(self.set.plug_dirs.iter().cloned());
        self.plugs.scan = Some(plug::scan(&dirs, &self.plugs.list, again));
        self.plugs.list.clear();
        if again {
            // Плагин могли починить или поставить заново.
            self.plugs.broken.clear();
            self.sent = None;
        }
    }

    /// Папка или файл плагина, который показал человек.
    pub fn add_plug_dir(&mut self, p: PathBuf) {
        if !self.set.plug_dirs.contains(&p) {
            self.set.plug_dirs.push(p);
            self.save_settings();
        }
        self.look_for_plugs(true);
    }

    /// Строки списка плагинов. Возвращает тот, который выбрали.
    pub fn plug_rows(&mut self, ui: &mut Ui, synth: bool, now: Option<&Vst>) -> Option<Vst> {
        self.want_plugs();
        let th = self.th();
        let mut pick = None;
        let mut good: Vec<(&Found, &Class)> = self.plugs.list.iter().filter(|f| f.bad.is_none()).flat_map(|f| f.classes.iter().filter(|c| c.synth == synth).map(move |c| (f, c))).collect();
        good.sort_by_key(|x| x.1.name.to_lowercase());
        for (f, c) in &good {
            let on_ = now.is_some_and(|v| v.path == f.path && v.cid == c.cid);
            let r = row_h(ui, &th, 28.0, None, &c.name, &c.name, &c.maker, on_);
            hint(&r, if synth { "Loads this plugin and opens its window" } else { "Adds this plugin and opens its window" });
            if r.clicked() {
                pick = Some(Vst { path: f.path.clone(), cid: c.cid.clone(), name: c.name.clone(), maker: c.maker.clone(), state: Default::default() });
            }
        }
        if let Some(s) = &self.plugs.scan {
            menu_head(ui, &th, &t!("Checking plugins: {} of {}", s.done, s.total));
        } else if good.is_empty() {
            let dir = plug::places().first().map(|p| p.display().to_string()).unwrap_or_default();
            menu_head(ui, &th, if synth { "No VST3 instruments found" } else { "No VST3 effects found" });
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.vertical(|ui| label(ui, &t!("Install a 64-bit VST3 plugin and look again. They usually go to {}", dir), 12.0, th.mute));
            });
            ui.add_space(4.0);
        }
        let mut bad: Vec<(String, String)> = self
            .plugs
            .list
            .iter()
            .filter_map(|f| Some((Path::new(&f.path).file_stem()?.to_string_lossy().into_owned(), f.bad.clone()?)))
            .collect();
        bad.sort();
        if !bad.is_empty() {
            menu_head(ui, &th, "Not working");
            for (name, why) in bad {
                let r = row_h(ui, &th, 28.0, None, &name, &name, "", false);
                hint(&r, &why);
                if r.clicked() {
                    self.note(format!("{name}: {}", tr(&why)), true);
                }
            }
        }
        ui.separator();
        if item(ui, "Look for plugins again") {
            self.look_for_plugs(true);
        }
        if item(ui, "Add a plugin folder") {
            if let Some(d) = ask_file(|d| d.pick_folder()) {
                self.add_plug_dir(d);
            }
        }
        pick
    }

    // ---------- Связь с проектом ----------

    fn plug_sr(&self) -> f32 {
        self.out.as_ref().map_or(48000.0, |o| o.sr)
    }

    /// Открывает плагины, которые появились в проекте, и закрывает те, которых больше нет.
    pub fn sync_rack(&mut self) {
        let want: HashMap<u32, Vst> = self.p.plugs().map(|(id, v)| (id, v.clone())).collect();
        if want.is_empty() && self.plugs.rack.is_empty() {
            return;
        }
        let sr = self.plug_sr();
        let kept = |id: &u32, now: &Rack| want.contains_key(id) && now.contains_key(id);
        let old = std::mem::take(&mut self.plugs.rack);
        for (id, x) in old {
            if want.get(&id).is_some_and(|v| x.same(v)) {
                self.plugs.rack.insert(id, x);
            }
        }
        let rack = &self.plugs.rack;
        self.plugs.wins.retain(|w| kept(&w.id, rack));
        self.plugs.broken.retain(|id, b| want.get(id).is_some_and(|v| v.same(&b.0)));
        for (id, v) in want {
            if let Some(x) = self.plugs.rack.get(&id) {
                // Отмена или другой проект вернули старые настройки.
                if x.known() != v.state {
                    x.load(&v.state);
                }
                continue;
            }
            if self.plugs.broken.contains_key(&id) {
                continue;
            }
            if self.plugs.suspects.iter().any(|s| s.0 == v.path && s.1 == v.cid) {
                self.note(format!("{}: {}", v.name, tr(plug::SUSPECT)), true);
                self.plugs.broken.insert(id, (v, plug::SUSPECT));
                continue;
            }
            if !self.frozen() {
                // Чужой плагин может уронить программу. Работу сохраняем до того, как он откроется.
                if self.dirty() {
                    let _ = io::save_project(&self.p, &Self::autosave_path());
                }
                self.mark_plugs(Some(&v));
            }
            match Plug::open(&v, sr, false) {
                Ok(x) => {
                    self.plugs.rack.insert(id, x);
                }
                Err(e) => {
                    self.note(format!("{}: {}", v.name, tr(e)), true);
                    self.plugs.broken.insert(id, (v, e));
                }
            }
        }
        if !self.frozen() {
            self.mark_plugs(None);
        }
    }

    /// Записывает на диск, какие плагины работают прямо сейчас. `next` вот-вот откроется.
    fn mark_plugs(&mut self, next: Option<&Vst>) {
        let mut v: Vec<(&str, &str)> = self.p.plugs().filter(|(id, _)| self.plugs.rack.contains_key(id)).map(|x| x.1).chain(next).map(|v| (v.path.as_str(), v.cid.as_str())).collect();
        v.sort_unstable();
        v.dedup();
        self.plugs.in_use.write(&io::home(), &v);
    }

    /// Вспоминает, какие плагины работали, когда программа упала.
    pub fn recall_plugs(&mut self) {
        if !self.frozen() {
            self.plugs.suspects = plug::InUse::suspects(&io::home());
        }
    }

    /// Отдельные копии плагинов для экспорта: живой звук им не мешает.
    pub fn offline_rack(&mut self) -> Rack {
        self.pull_plugs(true);
        self.p.plugs().filter_map(|(id, v)| Some((id, Plug::open(v, 44100.0, true).ok()?))).collect()
    }

    /// Переносит настройки из плагинов в проект.
    pub fn pull_plugs(&mut self, all: bool) {
        for (id, x) in &self.plugs.rack {
            if !(all || x.settled()) {
                continue;
            }
            if let (Some(s), Some(v)) = (x.news(), self.p.plug_mut(*id)) {
                v.state = s;
            }
        }
    }

    /// Всё, что плагинам нужно от программы в каждом кадре.
    pub fn plug_frame(&mut self, ctx: &Context) {
        plug::bury();
        if let Some(s) = &mut self.plugs.scan {
            while let Ok(f) = s.rx.try_recv() {
                s.done += 1;
                self.plugs.list.push(f);
            }
            if s.done >= s.total {
                self.plugs.scan = None;
                if !self.frozen() {
                    if let Ok(d) = serde_json::to_vec_pretty(&self.plugs.list) {
                        let _ = io::write_safe(&Self::plug_cache(), &d);
                    }
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        if self.plugs.rack.is_empty() {
            return;
        }
        let mut late = false;
        for x in self.plugs.rack.values() {
            late |= x.post();
        }
        if late {
            // Задержка изменилась: движок должен заново выровнять дорожки.
            self.sent = None;
        }
        if self.plugs.wins.iter().any(Win::closed) {
            self.pull_plugs(true);
            self.plugs.wins.retain(|w| !w.closed());
        } else {
            self.pull_plugs(false);
        }
        if self.playing() && self.song_mode {
            let pos = self.pos();
            for a in self.p.autos.iter().filter(|a| a.on) {
                if let (Target::Plug(id, k), Some(v)) = (a.target, a.at(pos)) {
                    if let Some(x) = self.plugs.rack.get(&id) {
                        x.show(k, v as f64);
                    }
                }
            }
        }
        if !self.plugs.wins.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    /// Открывает окно плагина или показывает уже открытое.
    pub fn open_plug(&mut self, id: u32) {
        if let Some(w) = self.plugs.wins.iter().find(|w| w.id == id) {
            return w.front();
        }
        let Some(x) = self.plugs.rack.get(&id).cloned() else { return };
        let name = self.p.plugs().find(|q| q.0 == id).map(|q| q.1.name.clone()).unwrap_or_default();
        match Win::open(id, &x, &name) {
            Some(w) => self.plugs.wins.push(w),
            None => {
                self.plugs.bare.insert(id);
                self.note(t!("{} has no window of its own, so its controls are listed here", name), false);
            }
        }
    }

    /// Программа закрывается: сначала звук, потом окна, потом сами плагины.
    pub fn close_plugs(&mut self) {
        self.job = None;
        self.out = None;
        self.tx = None;
        self.keep.clear();
        if let Ok(mut g) = self.shared.inbox.lock() {
            *g = None;
        }
        self.plugs.wins.clear();
        self.plugs.rack.clear();
        self.plugs.scan = None;
        plug::bury();
        self.plugs.in_use.clear();
    }

    // ---------- Имена для автоматизации ----------

    pub fn plug_value(&self, id: u32, k: u32) -> f32 {
        self.plugs.rack.get(&id).map_or(0.5, |x| x.get(k) as f32).clamp(0.0, 1.0)
    }

    pub fn plug_target(&self, id: u32, k: u32) -> (String, usize) {
        let knob = self.plugs.rack.get(&id).and_then(|x| x.param(k)).map_or("?".into(), |p| p.name);
        let fx = |v: &[Effect]| v.iter().find(|f| f.uid == id).map(|f| tr(f.title()).to_string());
        for t in &self.p.tracks {
            if t.id == id {
                return (format!("{}: {knob}", tr(&t.name)), t.color);
            }
            if let Some(f) = fx(&t.fx) {
                return (format!("{}: {f}, {knob}", tr(&t.name)), t.color);
            }
        }
        for g in &self.p.groups {
            if let Some(f) = fx(&g.fx) {
                return (format!("{}: {f}, {knob}", tr(&g.name)), g.color);
            }
        }
        for b in &self.p.buses {
            if let Some(f) = fx(&b.fx) {
                return (format!("{}: {f}, {knob}", tr(&b.name)), 9);
            }
        }
        (fx(&self.p.master_fx).map_or("?".into(), |f| format!("{}: {f}, {knob}", tr("Master"))), 9)
    }

    /// Последние тронутые ручки всех плагинов: их предлагает меню автоматизации.
    pub fn plug_moved(&self) -> Vec<Target> {
        let mut v: Vec<Target> = self.p.plugs().filter_map(|(id, _)| Some(Target::Plug(id, self.plugs.rack.get(&id)?.touched()?.id))).collect();
        v.truncate(8);
        v
    }

    // ---------- Карточки ----------

    /// Почему плагин молчит и кнопка, чтобы попробовать ещё раз.
    fn plug_silent(&mut self, ui: &mut Ui, id: u32) {
        let th = self.th();
        let why = self.plugs.broken.get(&id).map_or("Loading", |b| b.1);
        ui.vertical(|ui| {
            ui.set_max_width(ui.available_width().min(420.0));
            ui.add(Label::new(RichText::new(tr(why)).font(font(12.5)).color(if why == "Loading" { th.dim } else { th.bad })).wrap());
            let go = if why == plug::SUSPECT { "Turn on" } else { "Try again" };
            if why != "Loading" && btn(ui, &th, go, Look::Key).clicked() {
                self.plugs.suspects.clear();
                self.plugs.broken.retain(|k, b| *k != id && b.1 != plug::SUSPECT);
                self.sent = None;
            }
        });
    }

    /// Инструмент-плагин на странице звука: кнопка окна и список всех ручек.
    pub fn plug_card(&mut self, ui: &mut Ui, i: usize, h: f32) {
        let th = self.th();
        let id = self.p.tracks[i].id;
        card(&th).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let Some(x) = self.plugs.rack.get(&id).cloned() else { return self.plug_silent(ui, id) };
            let all = x.params();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if !self.plugs.bare.contains(&id) {
                    let r = btn(ui, &th, "Open the plugin window", Look::Main);
                    hint(&r, "Shows the plugin the way its makers drew it. Its settings are saved with the track");
                    if r.clicked() {
                        self.plugs.show = Some(id);
                    }
                }
                if all.len() > 12 {
                    let e = ui.add(TextEdit::singleline(&mut self.plugs.find).hint_text(tr("Search controls")).font(font(13.0)).desired_width(150.0));
                    mark(ui.ctx(), "Search controls", e.rect);
                }
            });
            let q = if all.len() > 12 { self.plugs.find.trim().to_lowercase() } else { String::new() };
            ui.add_space(4.0);
            self.plug_knobs(ui, id, &x, &q, h);
        });
    }

    /// Список ручек плагина, в котором есть слово `q`.
    fn plug_knobs(&mut self, ui: &mut Ui, id: u32, x: &Arc<Plug>, q: &str, h: f32) {
        let th = self.th();
        let all = x.params();
        let list: Vec<&plug::Param> = all.iter().filter(|p| p.open() && (q.is_empty() || p.name.to_lowercase().contains(q))).collect();
        if list.is_empty() {
            return label(ui, if q.is_empty() { "This plugin has no controls of its own" } else { "Nothing found" }, 13.0, th.mute);
        }
        let tall = (list.len() as f32 * ROW).min(h.max(ROW * 4.0));
        ScrollArea::vertical().id_salt(("knobs", id)).max_height(tall).auto_shrink([false, true]).show_rows(ui, ROW - ui.spacing().item_spacing.y, list.len(), |ui, rows| {
            for p in &list[rows] {
                self.plug_knob(ui, id, x, p);
            }
        });
    }

    /// Одна ручка плагина: имя, полоска и значение его словами.
    fn plug_knob(&mut self, ui: &mut Ui, id: u32, x: &Arc<Plug>, p: &plug::Param) {
        let th = self.th();
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW - ui.spacing().item_spacing.y), Sense::click_and_drag());
        let mut v = x.get(p.id).clamp(0.0, 1.0);
        let name_w = (r.width() * 0.36).clamp(80.0, 220.0);
        let text_w = (r.width() * 0.28).clamp(60.0, 130.0);
        let run = Rect::from_min_max(pos2(r.left() + name_w + 8.0, r.center().y - 2.0), pos2(r.right() - text_w - 8.0, r.center().y + 2.0));
        if let Some(m) = resp.interact_pointer_pos().filter(|m| resp.is_pointer_button_down_on() && m.x > run.left() - 10.0 && ui.input(|i| i.pointer.primary_down())) {
            let mut n = ((m.x - run.left()) / run.width()).clamp(0.0, 1.0) as f64;
            if p.steps > 0 {
                n = (n * p.steps as f64).round() / p.steps as f64;
            }
            if (n - v).abs() > 1e-6 {
                x.set(p.id, n);
                v = n;
            }
        }
        if resp.double_clicked() {
            x.set(p.id, p.def);
            v = p.def;
        }
        let g = ui.painter();
        let hot = resp.hovered() || resp.dragged();
        g.text(r.left_center(), Align2::LEFT_CENTER, fit(g, &p.name, font(13.0), name_w), font(13.0), if hot { th.text } else { th.dim });
        g.rect_filled(run, 2, th.well);
        let k = run.left() + run.width() * v as f32;
        g.rect_filled(Rect::from_min_max(run.min, pos2(k, run.bottom())), 2, if hot { th.text } else { th.mute });
        g.rect_filled(Rect::from_center_size(pos2(k, r.center().y), vec2(6.0, 14.0)), 2, if hot { th.text } else { th.dim });
        g.text(r.right_center(), Align2::RIGHT_CENTER, fit(g, &x.text(p.id, v), font(12.5), text_w), font(12.5), th.text);
        mark(ui.ctx(), &format!("knob {}", p.name), Rect::from_center_size(run.center(), vec2(4.0, 4.0)));
        hint(&resp, "Drag to change, double-click to reset, right-click to automate");
        resp.context_menu(|ui| {
            ui.set_width(200.0);
            if item(ui, "Automate") {
                self.acts.push(Act::Automate(Target::Plug(id, p.id)));
                ui.close();
            }
        });
    }

    /// Плагин внутри карточки эффекта: кнопка окна и последняя тронутая ручка.
    pub fn plug_fx(&mut self, ui: &mut Ui, id: u32) {
        let th = self.th();
        let Some(x) = self.plugs.rack.get(&id).cloned() else { return self.plug_silent(ui, id) };
        if self.plugs.bare.contains(&id) {
            return self.plug_knobs(ui, id, &x, "", ROW * 5.0);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let r = btn(ui, &th, "Open window", Look::Key);
            hint(&r, "Shows the plugin the way its makers drew it. Its settings are saved with the track");
            if r.clicked() {
                self.plugs.show = Some(id);
            }
            match x.touched() {
                Some(p) => {
                    let w = ui.available_width().min(280.0);
                    let text = format!("{}: {}", p.name, x.text(p.id, x.get(p.id)));
                    label(ui, &fit(ui.painter(), &text, font(12.5), w), 12.5, th.dim);
                    let r = btn(ui, &th, "Automate this control", Look::Key);
                    hint(&r, "Makes the control you moved last move by itself during the track");
                    if r.clicked() {
                        self.acts.push(Act::Automate(Target::Plug(id, p.id)));
                    }
                }
                None => label(ui, "Move a control in the window to automate it here", 12.0, th.mute),
            }
        });
    }

    pub fn wake_plugs(ctx: &Context) {
        let ctx = ctx.clone();
        let _ = host::WAKE.set(Box::new(move || ctx.request_repaint()));
    }
}
