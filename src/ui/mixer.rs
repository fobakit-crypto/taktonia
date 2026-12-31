//! Вкладка «Mixer»: полосы пульта, стрелочный индикатор и цепочка эффектов.
use super::*;

const STRIP: f32 = 96.0;
const MASTER: f32 = 204.0;
/// Высота цепочки эффектов. Она же стоит на вкладке «Sound».
pub const FX_H: f32 = 164.0;

pub fn db_text(vol: f32) -> String {
    let db = 20.0 * (vol * vol * 1.25).log10();
    if db < -80.0 {
        "-∞".into()
    } else if db.abs() < 0.05 {
        "0.0".into()
    } else {
        format!("{db:+.1}")
    }
}

/// Полоса микшера: чьё это имя, цвет и уровни.
struct Face {
    name: String,
    color: Color32,
    fx: Vec<(String, bool)>,
}

impl App {
    pub fn mixer_tab(&mut self, ui: &mut Ui) {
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
        let fx_h = FX_H;
        let h = (ui.available_height() - fx_h - 12.0).max(210.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = (ui.available_width() - MASTER - 12.0).max(200.0);
            ui.allocate_ui(vec2(w, h), |ui| {
                ScrollArea::horizontal().id_salt("strips").auto_shrink([false, false]).max_height(h).show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for s in self.strips() {
                            self.strip(ui, s, h - 10.0);
                        }
                    });
                });
            });
            ui.add_space(4.0);
            self.strip(ui, Strip::Master, h - 10.0);
        });
        self.chain(ui, fx_h);
    }

    /// Включает всё, что было заглушено.
    pub fn unmute_all(&mut self) {
        self.p.tracks.iter_mut().for_each(|t| (t.mute, t.solo) = (false, false));
        self.p.groups.iter_mut().for_each(|g| (g.mute, g.solo) = (false, false));
    }

    fn strip(&mut self, ui: &mut Ui, s: Strip, h: f32) {
        let th = self.th();
        let main = s == Strip::Master;
        let width = if main { MASTER } else { STRIP };
        let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
        let bg = ui.interact(rect, ui.scope_id().with(("strip", s)), Sense::click());
        let list = |v: &[Effect]| v.iter().map(|f| (f.title().to_string(), f.on)).collect::<Vec<_>>();
        let (face, mut vol, mut pan) = match s {
            Strip::Track(i) => {
                let t = &self.p.tracks[i];
                (Face { name: tr(&t.name).into(), color: col(t.color), fx: list(&t.fx) }, t.vol, t.pan)
            }
            Strip::Group(i) => {
                let g = &self.p.groups[i];
                (Face { name: tr(&g.name).into(), color: col(g.color), fx: list(&g.fx) }, g.vol, 0.0)
            }
            _ => (Face { name: tr("Master").into(), color: th.lamp, fx: list(&self.p.master_fx) }, self.p.master_vol, 0.0),
        };
        let chosen = self.strip == s;
        mark(ui.ctx(), &format!("strip {s:?}"), Rect::from_min_size(rect.min, vec2(width, 24.0)));
        let p = ui.painter_at(rect);
        let edge = if chosen { mix(th.key, th.text, 0.3) } else { th.line };
        p.rect(rect, 6, if chosen { mix(th.card, th.key, 0.6) } else { th.card }, Stroke::new(1.0, edge), StrokeKind::Inside);
        hint(&bg, "Click shows the effects of this track below");
        if bg.clicked() {
            match s {
                Strip::Track(i) => self.pick_track(i),
                _ => self.strip = s,
            }
        }
        if self.has_menu(s) {
            bg.context_menu(|ui| self.strip_menu(ui, s));
        }
        let mut top = rect.top() + 8.0;
        // В низком окне вставки прячем: важнее ход фейдера.
        let tall = h > 330.0;
        if main && tall {
            vu(&p, Rect::from_min_size(pos2(rect.left() + 12.0, top + 4.0), vec2(MASTER - 24.0, 92.0)), self.needle, self.clip_lit(), true);
            top += 112.0;
        }

        // Вставки: какие эффекты стоят на дорожке.
        if tall {
            let n = if main { ((rect.bottom() - 48.0 - top) / 22.0).min(6.0) as usize } else { 4 };
            for k in 0..n {
                let b = Rect::from_min_size(pos2(rect.left() + 8.0, top + k as f32 * 22.0), vec2(STRIP - 16.0, 19.0));
                let Some((name, on_)) = face.fx.get(k) else {
                    p.rect_filled(b, 3, mix(th.card, th.well, 0.45));
                    continue;
                };
                p.rect_filled(b, 3, th.well);
                let more = face.fx.len() - k;
                let text = if k + 1 == n && more > 1 { format!("+{more}") } else { tr(name).to_string() };
                p.text(b.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, fit(&p, &text, font(11.0), b.width() - 10.0), font(11.0), if *on_ { th.dim } else { th.mute });
            }
            if !main {
                top += 94.0;
            }
        }

        let keys = pos2(rect.left() + 48.0, top + 7.0);
        let b = |k: f32| Rect::from_min_size(keys + vec2(k * 21.0, 0.0), vec2(19.0, 22.0));
        // У группы вместо панорамы кнопка, которая прячет её дорожки.
        if let Strip::Group(i) = s {
            let key = Rect::from_min_size(pos2(rect.left() + 8.0, top + 7.0), vec2(38.0, 22.0));
            let hidden = self.folded.contains(&self.p.groups[i].id);
            let tip = if hidden { "Show the tracks of this group" } else { "Hide the tracks of this group" };
            if mini(ui, &th, key, ui.scope_id().with(("fold", i)), "", None, tip) {
                self.fold(i);
            }
            let n = self.members(i).len();
            p.text(key.center() - vec2(6.0, 0.0), Align2::CENTER_CENTER, n.to_string(), font(12.0), th.dim);
            icon(&p, if hidden { Icon::Right } else { Icon::Left }, key.center() + vec2(9.0, 0.0), th.dim);
            mark(ui.ctx(), &format!("fold {i}"), key);
            let g = &mut self.p.groups[i];
            if mini(ui, &th, b(0.0), ui.scope_id().with(("gm", i)), "M", g.mute.then_some(th.bad), "Mute: silences the whole group") {
                g.mute = !g.mute;
            }
            if mini(ui, &th, b(1.0), ui.scope_id().with(("gs", i)), "S", g.solo.then_some(th.lamp), "Solo: only this group is heard") {
                g.solo = !g.solo;
            }
            top += 42.0;
        }
        // Панорама и клавиши M, S одной строкой.
        if let Strip::Track(i) = s {
            let at = pos2(rect.left() + 27.0, top + 18.0);
            let r = ui.interact(Rect::from_center_size(at, Vec2::splat(36.0)), ui.scope_id().with(("pan", s)), Sense::click_and_drag());
            if r.dragged_by(PointerButton::Primary) {
                let d = r.drag_delta();
                let raw = ui.data(|m| m.get_temp::<f32>(r.id)).unwrap_or(pan) + (d.x - d.y) / 90.0;
                ui.data_mut(|m| m.insert_temp(r.id, raw.clamp(-1.0, 1.0)));
                pan = if raw.abs() < 0.06 { 0.0 } else { raw.clamp(-1.0, 1.0) };
            } else {
                ui.data_mut(|m| m.remove::<f32>(r.id));
            }
            if r.double_clicked() {
                pan = 0.0;
            }
            cap(&p, &th, at, 16.0, pan * 0.5 + 0.5, 0.5, 11, r.hovered() || r.dragged());
            let side = if pan == 0.0 { tr("centre").to_string() } else { t!(if pan < 0.0 { "{}% left" } else { "{}% right" }, format!("{:.0}", pan.abs() * 100.0)) };
            hint(&r, t!("Pan: {}. Double-click to centre", side));
            let id = self.p.tracks[i].id;
            r.context_menu(|ui| {
                if item(ui, "Automate") {
                    self.acts.push(Act::Automate(Target::TrackPan(id)));
                    ui.close();
                }
            });
            let (m, so) = (self.p.tracks[i].mute, self.p.tracks[i].solo);
            if mini(ui, &th, b(0.0), ui.scope_id().with(("mm", i)), "M", m.then_some(th.bad), "Mute: silences this track") {
                self.p.tracks[i].mute = !m;
            }
            if mini(ui, &th, b(1.0), ui.scope_id().with(("ms", i)), "S", so.then_some(th.lamp), "Solo: only this track is heard") {
                self.p.tracks[i].solo = !so;
            }
            top += 42.0;
        }

        // Фейдер со шкалой в децибелах и столбик уровня.
        let left = if main { rect.left() + 100.0 } else { rect.left() };
        let run = Rect::from_min_max(pos2(left, top + 16.0), pos2(left + STRIP, rect.bottom() - 70.0));
        let y = |v: f32| run.bottom() - v.clamp(0.0, 1.0) * run.height();
        let slot = left + 44.0;
        for (name, v) in [("", 1.0), ("0", 0.8944), ("6", 0.6332), ("12", 0.4483), ("24", 0.2247), ("48", 0.0564), ("∞", 0.0)] {
            if name == "48" && run.height() < 150.0 {
                continue;
            }
            let zero = name == "0";
            p.hline(Rangef::new(left + 25.0, left + 36.0), y(v), Stroke::new(1.0, if zero { th.text } else { th.mute }));
            p.text(pos2(left + 21.0, y(v)), Align2::RIGHT_CENTER, name, font(10.0), if zero { th.text } else { th.mute });
        }
        p.rect_filled(Rect::from_center_size(pos2(slot, run.center().y), vec2(4.0, run.height() + 8.0)), 2, th.well);
        let r = ui.interact(Rect::from_x_y_ranges(Rangef::new(left + 24.0, left + 64.0), run.y_range().expand(14.0)), ui.scope_id().with(("vol", s)), Sense::click_and_drag());
        if r.dragged_by(PointerButton::Primary) {
            let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
            vol = (vol - r.drag_delta().y / run.height() * fine).clamp(0.0, 1.0);
        }
        let (usual, target) = self.strip_target(s);
        if r.double_clicked() {
            vol = usual;
        }
        fader_cap(&p, pos2(slot, y(vol)), r.hovered() || r.dragged());
        let bars = match s {
            Strip::Track(i) => vec![self.meters.get(i).copied().unwrap_or(0.0)],
            Strip::Group(i) => vec![self.pro.group[i % GROUPS]],
            _ => self.master_m.to_vec(),
        };
        let ladder_h = run.y_range().expand(4.0);
        for (k, lv) in bars.iter().enumerate() {
            let x = left + 74.0 + k as f32 * 9.0 - if main { 2.0 } else { 0.0 };
            ladder(&p, &th, Rect::from_x_y_ranges(Rangef::new(x, x + 6.0), ladder_h), *lv);
        }
        hint(&r, t!("Volume: {} dB. Double-click to reset, hold Shift for fine moves", db_text(vol)));
        if let Some(target) = target {
            r.context_menu(|ui| {
                if item(ui, "Automate") {
                    self.acts.push(Act::Automate(target));
                    ui.close();
                }
            });
        }
        p.text(pos2(left + STRIP * 0.5, rect.bottom() - 46.0), Align2::CENTER_CENTER, db_text(vol), font(12.0), th.dim);

        // Табличка с именем под фейдером, как лента с подписями на пульте.
        let tape = Rect::from_min_max(pos2(rect.left() + 6.0, rect.bottom() - 32.0), rect.max - vec2(6.0, 6.0));
        p.rect_filled(tape, 3, if matches!(s, Strip::Group(_)) { mix(th.well, face.color, 0.3) } else { th.well });
        self.group_line(ui, s, rect, 4.0);
        p.rect_filled(Rect::from_min_size(tape.min, vec2(tape.width(), 3.0)), CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, face.color);
        let snow = matches!(s, Strip::Track(i) if self.snow(&p, i, pos2(tape.left() + 11.0, tape.center().y + 1.5)));
        let own = Rect::from_min_max(tape.min + vec2(if snow { 18.0 } else { 0.0 }, 0.0), tape.max);
        p.text(own.center() + vec2(0.0, 1.5), Align2::CENTER_CENTER, fit(&p, &face.name, font(12.5), own.width() - 8.0), font(12.5), th.text);
        match s {
            Strip::Track(i) => {
                self.p.tracks[i].vol = vol;
                self.p.tracks[i].pan = pan;
            }
            Strip::Group(i) => self.p.groups[i].vol = vol,
            _ => self.p.master_vol = vol,
        }
    }

    pub fn chain(&mut self, ui: &mut Ui, h: f32) {
        let th = self.th();
        let s = self.strip;
        let name = self.strip_name(s);
        ui.add_space(2.0);
        ScrollArea::horizontal().id_salt("fx").auto_shrink([false, false]).max_height(h).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(168.0, h - 12.0), Sense::hover());
                let p = ui.painter();
                p.text(r.left_top() + vec2(8.0, 14.0), Align2::LEFT_CENTER, tr("Effects"), font(12.5), th.mute);
                p.text(r.left_top() + vec2(8.0, 34.0), Align2::LEFT_CENTER, fit(p, &name, font(15.0), 152.0), font(15.0), th.text);
                let place = Rect::from_min_size(r.left_top() + vec2(8.0, 50.0), vec2(152.0, 96.0));
                let mut c = ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::top_down(Align::Min)));
                c.spacing_mut().item_spacing.y = 4.0;
                let b = btn(&mut c, &th, "Add effect", Look::Menu);
                hint(&b, "Adds an effect. Sound passes through them from left to right");
                Popup::menu(&b).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.fx_menu(ui, s));
                self.fx_keys(&mut c, s);
                let n = self.fx_mut(s).len();
                if n == 0 {
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.add_space(8.0);
                        label(ui, "No effects on this track. Reverb is a good first one, it adds space", 13.0, th.mute);
                    });
                }
                for i in 0..n {
                    self.fx_card(ui, s, i, h - 12.0, n);
                }
            });
        });
    }

    pub fn fx_menu(&mut self, ui: &mut Ui, s: Strip) {
        let th = self.th();
        ui.set_width(330.0);
        let tabs = [("Built in", "Effects that come with Taktonia"), ("Plugins", "VST3 effects installed on this computer")];
        if let Some(k) = seg(ui, &th, self.plugs.tab as usize, &tabs) {
            self.plugs.tab = k == 1;
        }
        ui.add_space(2.0);
        ScrollArea::vertical().id_salt(self.plugs.tab).max_height(400.0).min_scrolled_height(400.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if self.plugs.tab {
                if let Some(v) = self.plug_rows(ui, false, None) {
                    self.acts.push(Act::AddPlug(s, v));
                    ui.close();
                }
                return;
            }
            for k in FxKind::ALL {
                if item_about(ui, &th, k.title(), k.about(), None) {
                    self.acts.push(Act::AddFx(s, k));
                    ui.close();
                }
            }
        });
    }

    fn fx_card(&mut self, ui: &mut Ui, s: Strip, i: usize, h: f32, n: usize) {
        let th = self.th();
        let mut acts = vec![];
        let f = &mut self.fx_mut(s)[i];
        let (kind, uid, mut on_) = (f.kind, f.uid, f.on);
        let name = f.title().to_string();
        let mut p = std::mem::take(&mut f.p);
        let frame = card(&th).inner_margin(Margin::symmetric(8, 8));
        let whole = ui.push_id(uid, |ui| {
            frame.show(ui, |ui| {
                ui.set_height(h - 18.0);
                ui.vertical(|ui| {
                    let w = (kind.defs().len() as f32 * KNOB_W).max(if kind == FxKind::Plugin { 280.0 } else { 200.0 });
                    ui.allocate_ui_with_layout(vec2(w, CTL), Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let short = if kind == FxKind::Plugin { fit(ui.painter(), &name, font(13.5), w - 124.0) } else { tr(&name).to_string() };
                        let r = btn_raw(ui, &th, &short, &name, Look::Lamp(on_));
                        hint(&r, "Turns the effect on or off, to compare");
                        if r.clicked() {
                            on_ = !on_;
                        }
                        if groups::fx_card_menu(&r) {
                            acts.push(Act::CopyFx(s, i));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_btn(ui, &th, Icon::Cross, 26.0, false, "Remove effect").clicked() {
                                acts.push(Act::DelFx(s, i));
                            }
                            if i + 1 < n && icon_btn(ui, &th, Icon::Right, 26.0, false, "Move later in the chain").clicked() {
                                acts.push(Act::MoveFx(s, i, 1));
                            }
                            if i > 0 && icon_btn(ui, &th, Icon::Left, 26.0, false, "Move earlier in the chain").clicked() {
                                acts.push(Act::MoveFx(s, i, -1));
                            }
                        });
                    });
                    ui.add_space(8.0);
                    if kind == FxKind::Plugin {
                        return self.plug_fx(ui, uid);
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        for (k, d) in kind.defs().iter().enumerate() {
                            if knob(ui, &th, d, &mut p[k]).automate {
                                acts.push(Act::Automate(Target::Fx(uid, k)));
                            }
                        }
                    });
                });
            });
        });
        if self.plugs.fresh == Some(uid) {
            self.plugs.fresh = None;
            ui.scroll_to_rect(whole.response.rect, None);
        }
        let f = &mut self.fx_mut(s)[i];
        (f.p, f.on) = (p, on_);
        self.acts.extend(acts);
    }
    /// Подбор громкостей: рендерим каждый инструмент отдельно и меряем его.
    pub fn auto_mix(&mut self) {
        self.spawn("Listening to the tracks", |s, prog, cancel| {
            let n = s.project.tracks.len().max(1);
            let mut out = vec![];
            for (i, t) in s.project.tracks.iter().enumerate() {
                if cancel.load(Relaxed) {
                    return Done::Err(tr("Mixing cancelled").into());
                }
                // Звук, который лежит прямо в треке, слушаем целиком.
                if !t.cuts.is_empty() {
                    let mut p = (*s.project).clone();
                    p.tracks = vec![Track { vol: 0.894_427_2, pan: 0.0, mute: false, solo: false, ..t.clone() }];
                    p.parts.iter_mut().for_each(|x| x.clips.clear());
                    p.groups.clear();
                    p.master_fx.clear();
                    p.autos.retain(|a| a.target == Target::Tempo);
                    p.master_vol = 0.894_427_2;
                    if let Some(v) = render(Snapshot::new(p, s.bank.clone(), Arc::default()).with(&s.plugs), 44100.0, &AtomicU32::new(0), cancel) {
                        out.push((t.id, volume_for(t, &v)));
                    }
                    prog.store(((i + 1) * 1000 / n) as u32, Relaxed);
                    continue;
                }
                // Берём часть, где у инструмента больше всего нот.
                let best = s.project.parts.iter().filter(|x| x.notes.get(&t.id).is_some_and(|v| !v.is_empty())).max_by_key(|x| x.notes[&t.id].len());
                if let Some(part) = best {
                    let mut p = (*s.project).clone();
                    p.tracks = vec![Track { vol: 0.894_427_2, pan: 0.0, mute: false, solo: false, ..t.clone() }];
                    p.parts = vec![Part { bars: part.bars.min(4), clips: vec![], mute: false, ..part.clone() }];
                    p.groups.clear();
                    p.master_fx.clear();
                    p.autos.clear();
                    p.master_vol = 0.894_427_2;
                    let snap = Snapshot::new(p, s.bank.clone(), Arc::new(vec![s.patches.get(i).cloned().flatten()])).with(&s.plugs);
                    if let Some(v) = render(snap, 44100.0, &AtomicU32::new(0), cancel) {
                        out.push((t.id, volume_for(t, &v)));
                    }
                }
                prog.store(((i + 1) * 1000 / n) as u32, Relaxed);
            }
            Done::Mix(out)
        });
    }
}

/// Какая громкость приведёт инструмент к привычному месту в миксе.
fn volume_for(t: &Track, v: &[f32]) -> f32 {
    // Громкость самых громких 50-мс кусков: тишина между нотами не мешает.
    let mut e: Vec<f32> = v.chunks(4410).map(|c| c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).collect();
    e.sort_by(|a, b| b.total_cmp(a));
    let top = &e[..(e.len() / 6).max(1)];
    let rms = (top.iter().sum::<f32>() / top.len() as f32).sqrt().max(1e-4);
    let want_db = match t.inst.kind {
        InstKind::Drum => match t.inst.p[0].round() as u32 {
            0 => -10.0,
            1 | 2 => -15.0,
            3 | 4 | 8 | 11 | 12 | 15 => -27.0,
            5 | 18 => -17.0,
            10 => -23.0,
            _ => -21.0,
        },
        // У живых инструментов место в миксе известно по семейству.
        InstKind::Real => match catalog::pic(&t.inst) {
            catalog::Pic::Bass => -14.0,
            catalog::Pic::Strings | catalog::Pic::Voice | catalog::Pic::Organ => -21.0,
            catalog::Pic::Brass | catalog::Pic::Sax | catalog::Pic::Wind => -18.0,
            _ => -19.0,
        },
        InstKind::Sub => -12.5,
        InstKind::Sampler => -15.0,
        InstKind::Choir | InstKind::Organ => -21.0,
        // Высоты нот здесь нет, поэтому бас и аккорды узнаём по имени дорожки.
        _ if ["bass", "бас"].iter().any(|w| t.name.to_lowercase().contains(w)) => -14.0,
        _ if ["chord", "аккорд"].iter().any(|w| t.name.to_lowercase().contains(w)) => -21.0,
        _ => -18.5,
    };
    let gain = 10f32.powf(want_db / 20.0) / rms;
    (gain / 1.25).sqrt().clamp(0.15, 1.0)
}
