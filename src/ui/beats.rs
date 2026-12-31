//! Вкладка «Beat»: клетки, по которым расставляются удары.
use super::*;

pub const HEAD: f32 = 232.0;
pub const RULER: f32 = 20.0;
pub const GAP: f32 = 4.0;

/// Что можно рисовать под сеткой: по одному значению на ноту.
pub const LANES: [(&str, &str); 4] = [
    ("Velocity", "How hard every note is played"),
    ("Pan", "Where every note sits between left and right"),
    ("Pitch", "Bends every note by up to 12 semitones. Hold Shift for steps smaller than a semitone"),
    ("Shift", "Moves every hit a little later than the grid"),
];

/// Значение ноты для полосы `k`, от 0 до 1.
pub fn lane_get(n: &Note, k: usize) -> f32 {
    match k {
        1 => n.pan * 0.5 + 0.5,
        2 => n.bend / BEND * 0.5 + 0.5,
        3 => (n.t % STEP) as f32 / STEP as f32,
        _ => n.vel,
    }
}

pub fn lane_set(n: &mut Note, k: usize, f: f32, fine: bool) {
    let side = f * 2.0 - 1.0;
    match k {
        1 => n.pan = if side.abs() < 0.08 { 0.0 } else { side },
        2 => n.bend = if fine { side * BEND } else { (side * BEND).round() },
        3 => n.t = n.t / STEP * STEP + ((f * STEP as f32) as u32).min(STEP - 1),
        _ => n.vel = f.max(0.08),
    }
}

/// Откуда растёт столбик: у панорамы и высоты от середины.
pub fn lane_zero(k: usize) -> f32 {
    if matches!(k, 1 | 2) { 0.5 } else { 0.0 }
}

pub fn lane_text(n: &Note, k: usize) -> String {
    match k {
        1 if n.pan == 0.0 => tr("centre").into(),
        1 => t!(if n.pan < 0.0 { "{}% left" } else { "{}% right" }, format!("{:.0}", n.pan.abs() * 100.0)),
        2 => format!("{:+.1} {}", n.bend, tr("st")),
        _ => format!("{:.0}%", lane_get(n, k) * 100.0),
    }
}

/// Что делает зажатая мышь: рисует или стирает.
#[derive(Default)]
pub struct Paint {
    mode: Option<bool>,
    last: Option<(usize, u32)>,
}

impl App {
    /// Дорожка редактируется клетками, а не нотами.
    pub fn is_step(&self, i: usize) -> bool {
        matches!(self.p.tracks[i].inst.kind, InstKind::Drum | InstKind::Sampler)
    }

    /// Длина паттерна: общая для «Beat» и «Piano roll».
    pub fn part_length(&mut self, ui: &mut Ui) {
        let th = self.th();
        const LENS: [u32; 5] = [1, 2, 4, 8, 16];
        let bars = self.p.parts[self.part].bars;
        let now = LENS.iter().position(|b| *b == bars).unwrap_or(9);
        // Нестандартная длина не подсвечена ни одной кнопкой, поэтому пишется словами.
        if now == 9 { label(ui, &t!("Bars: {}", bars), 13.0, th.text) } else { label(ui, "Bars", 13.0, th.mute) }
        let tip = "Pattern length in bars. When it grows, the notes repeat";
        if let Some(i) = seg(ui, &th, now, &[("1", tip), ("2", tip), ("4", tip), ("8", tip), ("16", tip)]) {
            self.resize_part(LENS[i]);
        }
        let r = btn(ui, &th, "Extend", Look::Menu);
        hint(&r, "Adds empty bars or repeats the whole pattern, up to 64 bars");
        Popup::menu(&r).show(|ui| {
            ui.set_width(250.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            for (name, n) in [("Add 1 empty bar", 1), ("Add 2 empty bars", 2), ("Add 4 empty bars", 4), ("Add 8 empty bars", 8)] {
                if item(ui, name) {
                    self.set_bars(bars + n);
                    ui.close();
                }
            }
            ui.separator();
            if item(ui, "Double it with a copy") {
                self.resize_part((bars * 2).min(MAX_BARS));
                ui.close();
            }
            if item(ui, "Cut the empty end off") {
                let last = self.p.parts[self.part].notes.values().flatten().map(|n| n.t + 1).max().unwrap_or(1);
                self.set_bars(last.div_ceil(self.p.bar()));
                ui.close();
            }
        });
    }

    /// Меняет длину паттерна: новое место остаётся пустым, лишние ноты отрезаются.
    pub fn set_bars(&mut self, bars: u32) {
        let bar = self.p.bar();
        let x = &mut self.p.parts[self.part];
        let (old, bars) = (x.bars, bars.clamp(1, MAX_BARS));
        if bars < old {
            let end = bars * bar;
            for v in x.notes.values_mut() {
                v.retain(|n| n.t < end);
                v.iter_mut().for_each(|n| n.len = n.len.min(end - n.t));
            }
            self.roll.selected.clear();
        }
        x.bars = bars;
        self.fit_blocks(old);
    }

    /// Блок, который играл паттерн ровно один раз, растёт вместе с ним, если дальше в треке свободно.
    fn fit_blocks(&mut self, old: u32) {
        let i = self.part;
        let new = self.p.parts[i].bars;
        if new <= old {
            return;
        }
        let starts: Vec<u32> = self.p.parts.iter().flat_map(|x| x.clips.iter().map(|c| c.bar)).collect();
        let mut stuck = false;
        for c in self.p.parts[i].clips.iter_mut().filter(|c| c.len == old && c.off == 0) {
            if starts.iter().any(|b| (c.bar + old..c.bar + new).contains(b)) { stuck = true } else { c.len = new }
        }
        if stuck {
            self.note(tr("In the track this pattern is still cut short: the next block starts right after it. Move the blocks apart in Arrange"), false);
        }
    }

    fn resize_part(&mut self, bars: u32) {
        let bar = self.p.bar();
        let x = &mut self.p.parts[self.part];
        let (was, old, new) = (x.bars, x.ticks(bar), bars * bar);
        if new > old {
            // Удлиняем: заполняем новое место копиями, чтобы не было пустоты.
            for v in x.notes.values_mut() {
                let base: Vec<Note> = v.iter().filter(|n| n.t < old).copied().collect();
                v.retain(|n| n.t < old);
                for k in 1..new.div_ceil(old) {
                    v.extend(base.iter().map(|n| Note { t: n.t + k * old, ..*n }).filter(|n| n.t < new));
                }
            }
        } else {
            for v in x.notes.values_mut() {
                v.retain(|n| n.t < new);
                v.iter_mut().for_each(|n| n.len = n.len.min(new - n.t));
            }
        }
        x.bars = bars;
        self.roll.selected.clear();
        self.fit_blocks(was);
    }

    pub fn beats_tab(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.horizontal(|ui| {
            self.part_length(ui);
            ui.add_space(8.0);
            let r = btn(ui, &th, "Generate beat", Look::Key);
            hint(&r, "Writes a random but rhythmic beat for every drum. Press again for another one");
            if r.clicked() {
                let bars = self.p.parts[self.part].bars;
                for t in self.p.tracks.iter().filter(|t| t.inst.kind == InstKind::Drum) {
                    let v = styles::beat(t.inst.p[0] as usize, bars, self.p.meter, &mut self.rng);
                    self.p.parts[self.part].notes.insert(t.id, v);
                }
            }
            let r = btn(ui, &th, "Clear drums", Look::Key);
            hint(&r, "Removes every hit in this pattern. Ctrl+Z brings them back");
            if r.clicked() {
                for t in self.p.tracks.iter().filter(|t| t.inst.kind == InstKind::Drum) {
                    self.p.parts[self.part].notes.remove(&t.id);
                }
            }
        });
        let vel_h = 88.0;
        let room = ui.available_height() - vel_h - 8.0;
        let rows = self.p.tracks.len();
        let row_h = ((room - 40.0 - RULER) / rows.max(1) as f32 - GAP).clamp(32.0, 46.0).floor();
        ScrollArea::vertical().id_salt("beats").max_height(room).auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, GAP);
                ui.vertical(|ui| {
                    ui.set_width(HEAD);
                    ui.add_space(RULER - GAP);
                    for i in 0..rows {
                        let (r, _) = ui.allocate_exact_size(vec2(HEAD, row_h), Sense::hover());
                        self.track_head(ui, i, r);
                    }
                    self.add_button(ui);
                });
                let w = ui.available_width();
                let all: Vec<usize> = (0..rows).collect();
                ScrollArea::horizontal().id_salt("grid").auto_shrink([false, true]).show(ui, |ui| self.grid(ui, row_h, w, &all));
            });
        });
        self.velocity(ui, vel_h, HEAD);
    }

    /// Сетка ударов. `list` это номера дорожек, которые сейчас видны.
    pub fn grid(&mut self, ui: &mut Ui, row_h: f32, w: f32, list: &[usize]) {
        let th = self.th();
        let bars = self.p.parts[self.part].bars;
        // Клеток в такте, в одной доле и в одном счёте.
        let m = self.p.meter();
        let (per_bar, group, unit) = (m.bar() / STEP, m.beat() / STEP, m.unit / STEP);
        let steps = bars * per_bar;
        let cw = (w / steps as f32).clamp(16.0, 120.0);
        let rows = list.len();
        let pitch = row_h + GAP;
        let (all, _) = ui.allocate_exact_size(vec2(cw * steps as f32, pitch * rows as f32 + RULER - GAP), Sense::hover());
        let rect = Rect::from_min_max(pos2(all.left(), all.top() + RULER - GAP), all.max);
        let r = ui.interact(rect, ui.scope_id().with("cells"), Sense::click_and_drag());
        let p = ui.painter_at(all);
        let pos = self.local_pos();
        let x_of = |s: u32| rect.left() + s as f32 * cw;
        // Линейка: такт и доли.
        for q in 0..steps / unit {
            let k = q % m.count;
            let strong = k == 0;
            // В тесноте подписаны только сильные доли.
            if !strong && if k % m.group == 0 { cw * group as f32 } else { cw * unit as f32 } < 40.0 {
                continue;
            }
            let t = if strong { format!("{}", q / m.count + 1) } else { format!("{}.{}", q / m.count + 1, k + 1) };
            p.text(pos2(x_of(q * unit) + 3.0, all.top() + 7.0), Align2::LEFT_CENTER, t, font(11.0), if strong { th.dim } else { th.mute });
        }
        let hover = r.hover_pos().map(|m| (((m.y - rect.top()) / pitch) as usize, ((m.x - rect.left()) / cw) as u32));
        // Клетки сгруппированы по долям, как на корпусе драм-машины.
        let pads = [mix(th.card, th.key, 0.9), mix(th.panel, th.key, 0.42)];
        for (row, &i) in list.iter().enumerate() {
            let top = rect.top() + row as f32 * pitch;
            let color = col(self.p.tracks[i].color);
            let id = self.p.tracks[i].id;
            let empty = vec![];
            let notes = self.p.parts[self.part].notes.get(&id).unwrap_or(&empty);
            let quiet = self.p.tracks[i].mute;
            if self.is_step(i) {
                let mut force = vec![0.0f32; steps as usize];
                for n in notes.iter().filter(|n| !n.mute) {
                    if let Some(f) = force.get_mut((n.t / STEP) as usize) {
                        *f = f.max(n.vel);
                    }
                }
                for s in 0..steps {
                    let c = Rect::from_min_size(pos2(x_of(s) + 1.0, top), vec2(cw - 2.0, row_h));
                    let f = force[s as usize];
                    let base = pads[(s % per_bar / group) as usize % 2];
                    let lit = pos.is_some_and(|x| (x as u32 / STEP) == s) && self.playing();
                    let fill = if f > 0.0 {
                        let k = mix(base, color, (0.3 + 0.7 * f) * if quiet { 0.3 } else { 1.0 });
                        if lit { mix(k, Color32::WHITE, 0.4) } else { k }
                    } else if lit {
                        mix(base, th.text, 0.1)
                    } else {
                        base
                    };
                    p.rect_filled(c, 3, if hover == Some((row, s)) { mix(fill, th.text, 0.12) } else { fill });
                }
            } else {
                // Мелодические дорожки показывают ноты в миниатюре, щелчок открывает редактор.
                let c = Rect::from_min_size(pos2(rect.left() + 1.0, top), vec2(rect.width() - 2.0, row_h));
                let over = hover.is_some_and(|h| h.0 == row);
                p.rect_filled(c, 3, if over { mix(th.well, th.key, 0.35) } else { th.well });
                p.rect_stroke(c, 3, Stroke::new(1.0, th.line), StrokeKind::Inside);
                mini_notes(&p, c.shrink2(vec2(0.0, 5.0)), notes, self.p.parts[self.part].ticks(m.bar()), if quiet { mix(th.well, color, 0.35) } else { color });
                if notes.is_empty() {
                    let t = if over { "Click to draw notes" } else { "No notes" };
                    p.text(c.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, tr(t), font(12.5), th.mute);
                }
            }
        }
        for b in 1..bars {
            p.vline(x_of(b * per_bar), all.y_range(), Stroke::new(1.0, mix(th.line, th.text, 0.35)));
        }
        if let Some(x) = pos {
            p.vline(rect.left() + x as f32 / STEP as f32 * cw, all.y_range(), Stroke::new(1.5, th.lamp));
        }
        hint(&r, "Click adds a hit, right click removes it. Hold the button to draw a row");

        let (down, right) = ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down()));
        if !down && !right {
            self.paint = Paint::default();
            return;
        }
        if !r.is_pointer_button_down_on() && !r.dragged() {
            return;
        }
        let Some(m) = r.interact_pointer_pos().filter(|m| rect.contains(*m)) else { return };
        let (row, s) = (((m.y - rect.top()) / pitch) as usize, ((m.x - rect.left()) / cw) as u32);
        let Some(&i) = list.get(row) else { return };
        if s >= steps || self.paint.last == Some((i, s)) {
            return;
        }
        if !self.is_step(i) {
            if self.paint.last.is_none() && down {
                self.pick_track(i);
                self.tab = Tab::Notes;
            }
            return;
        }
        // Во время ведения мыши держимся того ряда, где начали.
        if self.paint.last.is_some_and(|l| l.0 != i) {
            return;
        }
        self.paint.last = Some((i, s));
        let id = self.p.tracks[i].id;
        let v = self.p.parts[self.part].notes.entry(id).or_default();
        let has = v.iter().any(|n| n.t / STEP == s);
        let add = *self.paint.mode.get_or_insert(!right && !has);
        if add && !has {
            v.push(Note { t: s * STEP, len: STEP, key: 60, vel: if s % group == 0 { 0.95 } else { 0.78 }, ..Note::default() });
            if !self.playing() {
                self.preview(i, 60, 0.85);
            }
        } else if !add {
            v.retain(|n| n.t / STEP != s);
        }
        if self.sel != i {
            self.pick_track(i);
        }
    }

    /// Сила ударов выбранной дорожки. В Advanced ещё панорама, высота и сдвиг каждого удара.
    pub fn velocity(&mut self, ui: &mut Ui, h: f32, head: f32) {
        let th = self.th();
        if self.p.tracks.is_empty() {
            return;
        }
        let i = self.sel;
        let lane = if self.set.advanced { self.pro.lane } else { 0 };
        let fine = ui.input(|i| i.modifiers.shift);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), h - 4.0), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        let color = col(self.p.tracks[i].color);
        hint(&r, "Drag a bar up or down. Uneven hits make a beat sound played by hand");
        if self.set.advanced {
            for (k, (name, tip)) in LANES.iter().enumerate() {
                let step = (rect.height() / LANES.len() as f32).min(22.0);
                let b = Rect::from_min_size(rect.min + vec2(0.0, k as f32 * step), vec2(head, step));
                let q = ui.interact(b, ui.scope_id().with(("lane", k)), Sense::click());
                let on_ = lane == k;
                if on_ || q.hovered() {
                    p.rect_filled(b.shrink2(vec2(0.0, 1.0)), 3, if on_ { th.key } else { mix(th.card, th.key, 0.5) });
                }
                p.text(b.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, tr(name), font(12.0), if on_ { th.text } else { th.mute });
                mark(ui.ctx(), &format!("lane {name}"), b);
                hint(&q, tip);
                if q.clicked() {
                    self.pro.lane = k;
                }
            }
        } else {
            p.text(rect.left_top() + vec2(12.0, 16.0), Align2::LEFT_CENTER, tr("Velocity"), font(13.0), th.text);
            let name = fit(&p, tr(&self.p.tracks[i].name), font(12.5), head - 24.0);
            p.text(rect.left_top() + vec2(12.0, 35.0), Align2::LEFT_CENTER, name, font(12.5), th.mute);
        }
        let area = Rect::from_min_max(pos2(rect.left() + head + 8.0, rect.top()), rect.max);
        p.rect(area, 3, th.well, Stroke::new(1.0, th.line), StrokeKind::Inside);
        for k in [0.25, 0.5, 0.75] {
            p.hline(area.x_range().shrink(1.0), area.bottom() - area.height() * k, Stroke::new(1.0, alpha(th.line, 0.5)));
        }
        let total = self.p.parts[self.part].ticks(self.p.bar()) as f32;
        let id = self.p.tracks[i].id;
        let Some(v) = self.p.parts[self.part].notes.get_mut(&id) else { return };
        let cw = area.width() / (total / STEP as f32);
        let mut told = None;
        if let Some(m) = r.interact_pointer_pos().filter(|m| (r.dragged() || r.is_pointer_button_down_on()) && m.x >= area.left()) {
            let s = ((m.x - area.left()) / cw).max(0.0) as u32;
            let f = ((area.bottom() - m.y) / area.height()).clamp(0.0, 1.0);
            for n in v.iter_mut().filter(|n| n.t / STEP == s) {
                lane_set(n, lane, f, fine);
                told = Some((m, lane_text(n, lane)));
            }
        }
        let y_of = |f: f32| area.bottom() - 2.0 - (area.height() - 6.0) * f;
        let zero = y_of(lane_zero(lane));
        for n in v.iter() {
            let x = area.left() + (n.t / STEP * STEP) as f32 / total * area.width() + 2.0;
            let w = (cw * 0.34).clamp(3.0, 10.0);
            let y = y_of(lane_get(n, lane));
            p.rect_filled(Rect::from_two_pos(pos2(x, y), pos2(x + w, zero)), 0, mix(th.well, color, 0.55));
            p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(w, 2.0)), 0, color);
        }
        if let Some((m, text)) = told {
            let at = pos2(m.x.min(area.right() - 64.0) + 14.0, (m.y - 10.0).max(area.top() + 10.0));
            p.text(at, Align2::LEFT_CENTER, text, font(12.0), th.text);
        }
    }
}

/// Миниатюра нот внутри прямоугольника.
pub fn mini_notes(p: &Painter, r: Rect, notes: &[Note], total: u32, color: Color32) {
    let (Some(lo), Some(hi)) = (notes.iter().map(|n| n.key).min(), notes.iter().map(|n| n.key).max()) else { return };
    let span = (hi - lo).max(6) as f32 + 1.0;
    let h = (r.height() / span).clamp(2.0, 4.0);
    let mid = (hi as f32 + lo as f32) / 2.0;
    for n in notes.iter().filter(|n| n.t < total) {
        let x = r.left() + n.t as f32 / total as f32 * r.width();
        let w = (n.len as f32 / total as f32 * r.width() - 1.0).max(2.0);
        let y = r.center().y - (n.key as f32 - mid) / span * (r.height() - h);
        p.rect_filled(Rect::from_min_size(pos2(x, y - h / 2.0), vec2(w, h)), 0, color);
    }
}
