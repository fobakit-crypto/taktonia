//! Вкладка «Звук»: выбор инструмента, пресеты, ручки и клавиатура.
use super::*;

impl App {
    pub fn sound_tab(&mut self, ui: &mut Ui) {
        let th = self.th();
        if self.p.tracks.is_empty() {
            label(ui, "Add an instrument on the left first", 14.0, th.dim);
            return;
        }
        let i = self.sel;
        let kb = 124.0;
        // Эффекты дорожки стоят тут же, если для них есть место.
        let fx = if ui.available_height() > 560.0 { if self.p.tracks[i].fx.is_empty() { 108.0 } else { mixer::FX_H + 8.0 } } else { 0.0 };
        let room = ui.available_height() - kb - fx - 8.0;
        ScrollArea::vertical().id_salt("sound").max_height(room).auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                self.sound_list(ui, i, room - 4.0);
                ui.vertical(|ui| {
                    let kind = self.p.tracks[i].inst.kind;
                    self.sound_title(ui, i);
                    if kind == InstKind::Sampler {
                        self.sampler_card(ui, i);
                    }
                    if kind == InstKind::Plugin {
                        self.plug_card(ui, i, room - 140.0);
                    }
                    self.modules(ui, i, kind);
                });
            });
        });
        if fx > 0.0 {
            self.strip = Strip::Track(i);
            self.chain(ui, fx - 8.0);
        }
        self.keyboard(ui, kb);
    }

    /// Что сейчас выбрано: крупное имя и настоящий инструмент, который записан.
    fn sound_title(&mut self, ui: &mut Ui, i: usize) {
        let th = self.th();
        let inst = &self.p.tracks[i].inst;
        let name = catalog::title(inst);
        let made = inst.vst.as_ref().map_or(catalog::of(inst).map_or("", |x| x.1.made), |v| &v.maker);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let p = ui.painter();
        pic(p, catalog::pic(inst), r.left_center() + vec2(14.0, 0.0), 10.0, th.text);
        let g = p.layout_no_wrap(tr(name).into(), font(18.0), th.text);
        let x = r.left() + 34.0;
        let w = g.size().x;
        p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, th.text);
        let side = match inst.patch() {
            Some(id) if library::loading(&id) => tr("Loading"),
            _ => made,
        };
        p.text(pos2(x + w + 12.0, r.center().y + 2.0), Align2::LEFT_CENTER, side, font(13.0), th.mute);
    }

    /// Каталог звуков: слева разделы, справа то, что в них есть.
    fn sound_list(&mut self, ui: &mut Ui, i: usize, h: f32) {
        let th = self.th();
        let id = self.p.tracks[i].id;
        let here = catalog::page_of(&self.p.tracks[i].inst);
        let page = self.page.filter(|x| x.0 == id).map_or(here, |x| x.1);
        let h = h.clamp(200.0, catalog::PAGES as f32 * 28.0 + 14.0);
        card(&th).inner_margin(Margin::same(6)).show(ui, |ui| {
            ui.set_height(h - 14.0);
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
            ui.allocate_ui_with_layout(vec2(172.0, h - 14.0), Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical().id_salt("families").auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // Все разделы должны быть видны сразу, без прокрутки.
                    let tall = ((h - 14.0) / catalog::PAGES as f32).floor().clamp(21.0, 28.0);
                    for k in 0..catalog::PAGES {
                        let (name, about, icon) = catalog::page(k);
                        let r = row_h(ui, &th, tall, Some(icon), tr(name), name, "", k == page);
                        if k == here {
                            // Раздел, из которого взят нынешний звук.
                            ui.painter().rect_filled(Rect::from_center_size(r.rect.right_center() - vec2(8.0, 0.0), vec2(4.0, 10.0)), 1, th.lamp);
                        }
                        hint(&r, about);
                        if r.clicked() {
                            self.page = Some((id, k));
                        }
                    }
                });
            });
            let (r, _) = ui.allocate_exact_size(vec2(1.0, h - 14.0), Sense::hover());
            ui.painter().rect_filled(r, 0, th.line);
            ui.allocate_ui_with_layout(vec2(232.0, h - 14.0), Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical().id_salt(("sounds", page)).auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    self.page_rows(ui, page, Some(i));
                });
            });
        });
    }

    /// Звуки одного раздела. `to` это дорожка, на которую их ставить, без неё создаётся новая.
    pub fn page_rows(&mut self, ui: &mut Ui, page: usize, to: Option<usize>) {
        let th = self.th();
        let now = to.map(|i| self.p.tracks[i].inst.clone());
        let tip = if to.is_some() { "Loads this sound and plays it" } else { "Adds this instrument to the track" };
        let mut pick = None;
        match page {
            catalog::DRUM_PAGE => {
                let kit = now.as_ref().filter(|x| x.kind == InstKind::Drum).map_or(self.kit, |x| x.p[5]);
                let names = [
                    (KITS[0], "A natural kit recorded in a room"),
                    (KITS[1], "Dry and tight drums for songs"),
                    (KITS[2], "Synthesized drums for electronic music"),
                ];
                if let Some(k) = seg(ui, &th, kit.round() as usize, &names) {
                    self.kit = k as f32;
                    match now.as_ref().filter(|x| x.kind == InstKind::Drum) {
                        Some(x) => {
                            let mut x = x.clone();
                            x.p[5] = k as f32;
                            pick = Some(x);
                        }
                        None => ui.ctx().request_repaint(),
                    }
                }
                ui.add_space(4.0);
                for d in DRUM_ORDER {
                    let on_ = now.as_ref().is_some_and(|x| x.kind == InstKind::Drum && x.p[0].round() as usize == d);
                    let r = row(ui, &th, None, DRUMS[d], "", on_);
                    hint(&r, tip);
                    if r.clicked() {
                        pick = Some(styles::hit(d as f32, kit));
                    }
                }
                if kit > 1.5 {
                    menu_head(ui, &th, "Presets");
                    for (name, _) in InstKind::Drum.presets() {
                        let want = styles::preset(InstKind::Drum, name);
                        let r = row(ui, &th, None, name, "", now.as_ref() == Some(&want));
                        hint(&r, tip);
                        if r.clicked() {
                            pick = Some(want);
                        }
                    }
                }
            }
            catalog::SYNTH_PAGE => {
                for k in catalog::SYNTHS {
                    menu_head(ui, &th, k.title());
                    for (name, _) in k.presets() {
                        let want = styles::preset(k, name);
                        let on_ = now.as_ref().is_some_and(|x| x.kind == k && x.p == want.p);
                        let r = row(ui, &th, None, name, "", on_);
                        hint(&r, tip);
                        if r.clicked() {
                            pick = Some(want);
                        }
                    }
                }
            }
            catalog::PLUG_PAGE => {
                let v = self.plug_rows(ui, true, now.as_ref().and_then(|x| x.vst.as_deref()));
                pick = v.map(Instrument::plugin);
            }
            catalog::OWN_PAGE => {
                let r = row(ui, &th, None, "Choose a file", "", false);
                hint(&r, "Takes any sound from the computer: WAV, MP3, M4A or FLAC");
                if r.clicked() {
                    self.pick_wav(to);
                    ui.close();
                }
            }
            _ => {
                for s in catalog::FAMILIES[page].sounds {
                    let on_ = now.as_ref().and_then(catalog::of).is_some_and(|x| std::ptr::eq(x.1, s));
                    let r = row(ui, &th, None, s.name, if library::loading(s.id) { tr("Loading") } else { s.made }, on_);
                    hint(&r, tip);
                    if r.clicked() {
                        pick = Some(s.make());
                    }
                }
            }
        }
        if let Some(x) = pick {
            match to {
                Some(i) => self.set_sound(i, x),
                None => self.acts.push(Act::AddTrack(x.clone(), catalog::title(&x).into())),
            }
            ui.close();
        }
    }

    /// Меняет звук дорожки. Если имя дорожки совпадало со звуком, оно меняется вместе с ним.
    pub fn set_sound(&mut self, i: usize, inst: Instrument) {
        let t = &mut self.p.tracks[i];
        let id = t.id;
        if t.name == catalog::title(&t.inst) {
            t.name = catalog::title(&inst).into();
        }
        let other = t.inst.kind != inst.kind || inst.vst.is_some();
        if inst.vst.is_some() {
            self.plugs.show = Some(id);
        }
        t.inst = inst;
        self.page = None;
        if other {
            // Автоматизация старых ручек к новому инструменту не относится.
            self.p.autos.retain(|a| !matches!(a.target, Target::Inst(x, _) | Target::Plug(x, _) if x == id));
        }
        self.demo(i, self.demo_key(i), 0.85);
    }

    /// Ручки, собранные в модули по смыслу. Модули переносятся на новую строку целиком.
    fn modules(&mut self, ui: &mut Ui, i: usize, kind: InstKind) {
        let th = self.th();
        let defs = kind.defs();
        let mut groups: Vec<&str> = vec![];
        for d in defs {
            if !groups.contains(&d.group) {
                groups.push(d.group);
            }
        }
        let room = ui.available_width();
        let width = |n: usize| n as f32 * KNOB_W + 26.0;
        // Барабан и установку выбирают в списке, ручки для них лишние.
        let listed = |k: usize| kind == InstKind::Drum && (k == 0 || k == 5);
        let ids_of = |g: &str| (0..defs.len()).filter(|k| defs[*k].group == g && !listed(*k)).collect::<Vec<usize>>();
        let mut lines: Vec<Vec<&str>> = vec![vec![]];
        let mut used = 0.0;
        for g in groups {
            let w = width(ids_of(g).len()) + 8.0;
            if used > 0.0 && used + w > room {
                lines.push(vec![]);
                used = 0.0;
            }
            used += w;
            if let Some(l) = lines.last_mut() {
                l.push(g);
            }
        }
        for line in lines {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for g in line {
                    card(&th).show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            label(ui, g, 12.5, th.mute);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for k in ids_of(g) {
                                    let id = self.p.tracks[i].id;
                                    let r = knob(ui, &th, &defs[k], &mut self.p.tracks[i].inst.p[k]);
                                    if r.automate {
                                        self.acts.push(Act::Automate(Target::Inst(id, k)));
                                    }
                                    // Отпустил ручку: слышно, что изменилось.
                                    if (r.r.drag_stopped() || r.r.clicked()) && !self.playing() {
                                        self.preview(i, self.demo_key(i), 0.85);
                                    }
                                }
                            });
                        });
                    });
                }
            });
        }
    }

    pub fn demo_key(&self, i: usize) -> u8 {
        let t = &self.p.tracks[i];
        let id = t.id;
        // Играем в том регистре, где у инструмента ноты.
        let v = self.p.parts.get(self.part).and_then(|x| x.notes.get(&id)).filter(|v| !v.is_empty());
        match (t.inst.kind, v) {
            (InstKind::Drum, _) | (_, None) => t.inst.home_key(),
            (_, Some(v)) => v[0].key,
        }
    }

    pub fn pick_wav(&mut self, to: Option<usize>) {
        if let Some(f) = ask_file(|d| d.add_filter(tr("Sound files"), &io::SOUNDS).pick_file()) {
            self.import_wav(&f, to);
        }
    }

    pub fn sampler_card(&mut self, ui: &mut Ui, i: usize) {
        let th = self.th();
        let color = col(self.p.tracks[i].color);
        card(&th).show(ui, |ui| {
            ui.horizontal(|ui| {
                if btn(ui, &th, "Choose a file", Look::Key).clicked() {
                    self.pick_wav(Some(i));
                }
                let name = self.p.tracks[i].inst.sample.clone();
                let text = if name.is_empty() { tr("No file chosen. You can also drop one onto the window").into() } else { name };
                label(ui, &text, 13.0, th.dim);
            });
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::click_and_drag());
            let p = ui.painter_at(r);
            p.rect(r, 3, th.well, Stroke::new(1.0, th.line), StrokeKind::Inside);
            let Some(s) = self.sample(i) else { return };
            let n = r.width() as usize;
            let (a, b) = (self.p.tracks[i].inst.p[3], self.p.tracks[i].inst.p[4]);
            for x in (0..n).step_by(2) {
                let from = x * s.l.len() / n;
                let to = ((x + 2) * s.l.len() / n).max(from + 1).min(s.l.len());
                let skip = ((to - from) / 60).max(1);
                let pk = s.l[from..to].iter().step_by(skip).fold(0.0f32, |m, v| m.max(v.abs())).min(1.0);
                let k = x as f32 / n as f32;
                let c = if k >= a && k <= b { color } else { th.key };
                p.vline(r.left() + x as f32 + 1.0, Rangef::new(r.center().y - pk * 44.0 - 0.5, r.center().y + pk * 44.0 + 0.5), Stroke::new(1.6, c));
            }
            for k in [a, b] {
                p.vline(r.left() + k * r.width(), r.y_range(), Stroke::new(1.5, th.lamp));
            }
            hint(&resp, "The amber lines mark the start and the end of the sound. Drag the nearest one");
            if let Some(m) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
                let k = ((m.x - r.left()) / r.width()).clamp(0.0, 1.0);
                let q = &mut self.p.tracks[i].inst.p;
                if (k - q[3]).abs() < (k - q[4]).abs() { q[3] = k.min(q[4] - 0.01) } else { q[4] = k.max(q[3] + 0.01) }
            }
        });
    }

    /// Экранная клавиатура. Подписаны клавиши компьютера.
    fn keyboard(&mut self, ui: &mut Ui, h: f32) {
        let color = col(self.p.tracks[self.sel].color);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        let base = (self.p.tracks[self.sel].inst.home_key() as i32 / 12 * 12 + self.octave * 12).clamp(0, 96) as u8;
        let whites: Vec<u8> = (base..=(base + 28).min(127)).filter(|k| !matches!(k % 12, 1 | 3 | 6 | 8 | 10)).collect();
        let w = rect.width() / whites.len() as f32;
        const CAPS: [&str; 29] = [
            "Z", "S", "X", "D", "C", "V", "G", "B", "H", "N", "J", "M", "Q", "2", "W", "3", "E", "R", "5", "T", "6", "Y", "7", "U", "I", "9",
            "O", "0", "P",
        ];
        let held = self.held();
        let mouse = r.interact_pointer_pos().filter(|m| r.is_pointer_button_down_on() && rect.contains(*m));
        let bw = w * 0.62;
        let mut under = None;
        p.rect_filled(rect, 4, Color32::from_rgb(12, 12, 13));
        let white_rect = |n: usize| Rect::from_min_size(pos2(rect.left() + n as f32 * w + 0.5, rect.top() + 3.0), vec2(w - 1.0, h - 5.0));
        let black_rect = |n: usize| Rect::from_min_size(pos2(rect.left() + (n + 1) as f32 * w - bw / 2.0 - 1.0, rect.top() + 3.0), vec2(bw, h * 0.56));
        let has_black = |k: u8| matches!(k % 12, 0 | 2 | 5 | 7 | 9) && k < base + 28;
        if let Some(m) = mouse {
            under = whites.iter().enumerate().find(|(n, k)| has_black(**k) && black_rect(*n).contains(m)).map(|(_, k)| k + 1);
            under = under.or_else(|| whites.iter().enumerate().find(|(n, _)| white_rect(*n).contains(m)).map(|(_, k)| *k));
        }
        let down = |k: u8| held.contains(&k) || under == Some(k);
        for (n, k) in whites.iter().enumerate() {
            let c = if down(*k) { color } else { Color32::from_rgb(230, 227, 219) };
            let q = white_rect(n);
            p.rect_filled(q, CornerRadius { nw: 0, ne: 0, sw: 3, se: 3 }, c);
            p.text(q.center_bottom() - vec2(0.0, 13.0), Align2::CENTER_CENTER, CAPS[(k - base) as usize], font(12.5), alpha(on(c), 0.7));
            if k % 12 == self.p.root {
                p.text(q.center_bottom() - vec2(0.0, 30.0), Align2::CENTER_CENTER, key_name(*k), font(11.0), alpha(on(c), 0.55));
            }
        }
        for (n, k) in whites.iter().enumerate().filter(|x| has_black(*x.1)) {
            let c = if down(k + 1) { color } else { Color32::from_rgb(26, 26, 28) };
            let q = black_rect(n);
            p.rect_filled(q, CornerRadius { nw: 0, ne: 0, sw: 2, se: 2 }, c);
            p.text(q.center_bottom() - vec2(0.0, 12.0), Align2::CENTER_CENTER, CAPS[(k + 1 - base) as usize], font(12.0), alpha(on(c), 0.7));
        }
        hint(&r, "Play with the mouse or with the keys Z to M and Q to P. The keys [ and ] change the octave");
        // Мышиная нота живёт в общем списке под «клавишей», которой нет на клавиатуре.
        let old = self.keys.get(&Key::F35).copied();
        let same = match (old, under) {
            (Some(_), Some(k)) => ui.data(|d| d.get_temp::<u8>(Id::unique("mouse-key"))) == Some(k),
            (None, None) => true,
            _ => false,
        };
        if !same {
            if let Some((id, n)) = self.keys.remove(&Key::F35) {
                self.live_off(id, n);
            }
            if let Some(k) = under {
                let o = self.live_on(k, 0.85);
                self.keys.insert(Key::F35, o);
                ui.data_mut(|d| d.insert_temp(Id::unique("mouse-key"), k));
            }
        }
    }
}
