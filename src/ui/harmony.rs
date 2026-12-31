//! Дорожка аккордов над аранжировкой: щелчок по такту, выбор аккорда на слух.
use super::clips::Ruler;
use super::*;
use crate::chords::{Chord, KINDS, tonal};

pub const LANE: f32 = 30.0;
/// Подписи видов аккорда в меню.
const SHORT: [&str; KINDS.len()] = ["maj", "m", "7", "maj7", "m7", "dim", "aug", "sus2", "sus4"];

/// Аккорд, который тянут мышью.
struct Pull {
    was: Chord,
    /// За правый край или целиком.
    edge: bool,
    from: f32,
    base: Vec<Chord>,
}

#[derive(Default)]
pub struct Harmony {
    /// Открытое меню: где на экране и какой отрезок выбирают.
    menu: Option<(Pos2, u32, u32)>,
    pull: Option<Pull>,
}

impl Harmony {
    pub fn open(&self) -> bool {
        self.menu.is_some()
    }
}

/// Ряд одинаковых клавиш. Возвращает номер нажатой.
fn keys(ui: &mut Ui, th: &Th, names: &[String], lit: impl Fn(usize) -> bool) -> Option<usize> {
    const GAP: f32 = 4.0;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let w = (row.width() - GAP * (names.len() as f32 - 1.0)) / names.len() as f32;
    let mut out = None;
    for (i, name) in names.iter().enumerate() {
        let b = Rect::from_min_size(row.min + vec2(i as f32 * (w + GAP), 0.0), vec2(w, row.height()));
        let r = ui.interact(b, ui.scope_id().with(("key", row.top() as i32, i)), Sense::click());
        let on_ = lit(i);
        plate(ui, th, b, &r, if on_ { mix(th.key, th.text, 0.22) } else { th.key }, if on_ { th.dim } else { mix(th.key, th.text, 0.1) });
        ui.painter().text(b.center(), Align2::CENTER_CENTER, fit(ui.painter(), name, font(12.5), w - 4.0), font(12.5), th.text);
        r.widget_info(|| WidgetInfo::selected(Role::Button, true, on_, name));
        mark(ui.ctx(), &name.split_whitespace().collect::<Vec<_>>().join(" "), b);
        if r.clicked() {
            out = Some(i);
        }
    }
    out
}

impl App {
    /// Дорожка, которой показывают аккорд на слух: выбранная, если она не бас, иначе первая подходящая.
    fn chord_voice(&self) -> Option<usize> {
        let fits = |i: &usize| self.p.tracks.get(*i).is_some_and(|t| tonal(t) && t.inst.home_key() >= 48);
        Some(self.sel).filter(fits).or_else(|| (0..self.p.tracks.len()).find(fits))
    }

    fn hear(&mut self, c: &Chord) {
        // Пока трек играет, аккорд слышно в самой музыке.
        if self.playing() {
            return;
        }
        let Some(i) = self.chord_voice() else { return };
        for k in c.keys() {
            self.play_note(i, k, 0.7, 700);
        }
    }

    /// Первый аккорд в треке: за ним пойдут все мелодические дорожки.
    fn lead(&mut self) {
        if self.p.chords.is_empty() && !self.p.tracks.iter().any(|t| t.follow && tonal(t)) {
            let n = self.p.follow_all();
            if n > 0 {
                self.note(t!("Tracks that follow the chords: {}. Choose them in the Chords menu on the left", n), false);
            }
        }
    }

    fn put_chord(&mut self, c: Chord) {
        self.lead();
        self.p.set_chord(c);
        self.hear(&c);
    }

    fn put_progression(&mut self, bar: u32, prog: &[Chord; 4]) {
        self.lead();
        self.p.fill_chords(bar, prog);
        self.hear(&prog[0]);
    }

    /// Готовые последовательности, по две в ряд.
    fn progression_rows(&mut self, ui: &mut Ui, bar: u32) {
        let th = self.th();
        let list = self.p.progressions();
        for two in list.chunks(2) {
            let names: Vec<String> = two.iter().map(|p| p.iter().map(Chord::name).collect::<Vec<_>>().join("  ")).collect();
            if let Some(i) = keys(ui, &th, &names, |_| false) {
                self.put_progression(bar, &two[i]);
            }
        }
    }

    /// Табличка слева.
    pub fn chord_head(&mut self, ui: &mut Ui) {
        let th = self.th();
        let (rect, _) = ui.allocate_exact_size(vec2(self.song_head(), LANE), Sense::hover());
        let rect = rect.shrink2(vec2(0.0, 2.0));
        let r = ui.interact(rect, ui.scope_id().with("chords-head"), Sense::click());
        let p = ui.painter_at(rect);
        plaque(&p, &th, rect, th.dim, false, r.hovered());
        p.text(rect.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, tr("Chords"), font(14.0), th.text);
        caret(&p, rect.right_center() - vec2(14.0, 0.0), th.mute);
        mark(ui.ctx(), "chord track", rect);
        hint(&r, "The harmony of the track. Tracks that follow it change their notes to fit each chord, your patterns stay as they are");
        Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(300.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            menu_head(ui, &th, "Progressions for the whole track");
            self.progression_rows(ui, 0);
            if self.p.chords.is_empty() {
                return;
            }
            ui.separator();
            menu_head(ui, &th, "Follow the chords");
            ScrollArea::vertical().max_height(196.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for i in 0..self.p.tracks.len() {
                    let t = &self.p.tracks[i];
                    if tonal(t) && choice(ui, &th, tr(&t.name), t.follow) {
                        self.p.tracks[i].follow = !self.p.tracks[i].follow;
                    }
                }
            });
            ui.separator();
            if item(ui, "Remove all chords") {
                self.p.chords.clear();
                ui.close();
            }
        });
    }

    /// Сама дорожка: рисует аккорды и отвечает на мышь.
    pub fn chord_lane(&mut self, ui: &mut Ui, p: &Painter, lane: Rect, ruler: &Ruler) {
        let th = self.th();
        let (bar, unit) = (self.p.bar(), self.p.meter().unit);
        let r = ui.interact(lane, ui.scope_id().with("chord-lane"), Sense::click_and_drag());
        let box_of = |t: u32, len: u32| Rect::from_min_max(pos2(ruler.x(t as f64) + 0.5, lane.top() + 2.0), pos2(ruler.x((t + len) as f64) - 0.5, lane.bottom() - 2.0));
        p.rect_filled(lane, 0, mix(th.well, th.card, 0.6));
        p.hline(lane.x_range(), lane.bottom(), Stroke::new(1.0, alpha(th.line, 0.7)));
        for b in 0..8 {
            mark(ui.ctx(), &format!("chord {}", b + 1), box_of(b * bar, bar));
        }
        let free = self.song.harmony.menu.is_none() && self.song.menu.is_none();
        let m = r.hover_pos().filter(|m| free && ui.clip_rect().contains(*m));
        let tick = |x: f32| ((x - ruler.left) / ruler.px).max(0.0);
        let find = |v: &[Chord], x: f32| v.iter().find(|c| (c.t as f32..c.end() as f32).contains(&tick(x))).copied();
        let over = m.and_then(|m| find(&self.p.chords, m.x));
        // Тонкий край, за который аккорд растягивают.
        let on_edge = |c: &Chord, x: f32| {
            let b = box_of(c.t, c.len);
            b.width() > 24.0 && b.right() - x < 8.0
        };
        let now = (self.playing() && self.song_mode).then(|| self.pos() as u32);
        for c in &self.p.chords {
            let b = box_of(c.t, c.len);
            if !b.intersects(p.clip_rect()) {
                continue;
            }
            let live = now.is_some_and(|t| t >= c.t && t < c.end());
            let f = if live { mix(th.key, th.text, 0.22) } else if over == Some(*c) { mix(th.key, th.text, 0.08) } else { th.key };
            p.rect(b, 3, f, Stroke::new(1.0, mix(th.key, th.text, 0.12)), StrokeKind::Inside);
            // В узком такте остаётся хотя бы основной тон.
            let wide = |s: &str, size: f32| p.layout_no_wrap(s.into(), font(size), th.text).size().x;
            let (full, root) = (c.name(), NOTE_NAMES[c.root as usize % 12]);
            let pick = [(full.as_str(), 13.0, 16.0), (full.as_str(), 11.5, 4.0), (root, 11.5, 2.0)].into_iter().find(|x| wide(x.0, x.1) + x.2 <= b.width());
            if let Some((s, size, _)) = pick {
                if b.width() > 60.0 {
                    p.text(b.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, s, font(size), th.text);
                } else {
                    p.text(b.center(), Align2::CENTER_CENTER, s, font(size), th.text);
                }
            }
        }
        if self.p.chords.is_empty() && !self.song.harmony.open() {
            let at = pos2(ui.clip_rect().left() + 16.0, lane.center().y);
            p.text(at, Align2::LEFT_CENTER, tr("Click a bar and pick a chord, the melody and the bass will follow it"), font(13.0), th.mute);
        }
        // Свободное место в такте под мышью.
        let gap = |x: f32| {
            let t = tick(x) as u32;
            let (a, b) = (t / bar * bar, t / bar * bar + bar);
            let lo = self.p.chords.iter().map(Chord::end).filter(|e| *e <= t).max().unwrap_or(0).max(a);
            let hi = self.p.chords.iter().map(|c| c.t).filter(|s| *s > t).min().unwrap_or(b).min(b);
            (lo, hi - lo)
        };
        hint(&r, if over.is_some() { "Click changes the chord, drag moves it, the right edge extends it. Ctrl+drag copies, right click deletes" } else { "Click picks a chord for this bar" });
        if let Some(m) = m {
            match over {
                Some(c) => ui.ctx().set_cursor_icon(if on_edge(&c, m.x) { CursorIcon::ResizeHorizontal } else { CursorIcon::PointingHand }),
                None => {
                    let (t, len) = gap(m.x);
                    p.rect_stroke(box_of(t, len), 3, Stroke::new(1.0, mix(th.key, th.text, 0.2)), StrokeKind::Inside);
                }
            }
            if r.clicked() {
                let (t, len) = over.map_or_else(|| gap(m.x), |c| (c.t, c.len));
                if t < 1999 * bar && len > 0 {
                    let b = box_of(t, len);
                    self.song.harmony.menu = Some((pos2(b.left().max(ui.clip_rect().left()), b.bottom() + 4.0), t, len));
                    if let Some(c) = over {
                        self.hear(&c);
                    }
                }
            }
            if let (true, Some(c)) = (r.secondary_clicked(), over) {
                self.p.chords.retain(|x| *x != c);
            }
        }
        let (origin, at, copy) = ui.input(|i| (i.pointer.press_origin(), i.pointer.interact_pos(), i.modifiers.command));
        if let (true, true, Some(o)) = (r.drag_started_by(PointerButton::Primary), free, origin) {
            if let Some(c) = find(&self.p.chords, o.x) {
                let edge = on_edge(&c, o.x);
                let mut base = self.p.chords.clone();
                if edge || !copy {
                    base.retain(|x| *x != c);
                }
                self.song.harmony.pull = Some(Pull { was: c, edge, from: o.x, base });
            }
        }
        if let Some(q) = self.song.harmony.pull.take() {
            if let (true, Some(m)) = (r.dragged() || r.drag_stopped(), at) {
                // Издалека аккорды встают на такты, вблизи на доли.
                let step = if unit as f32 * ruler.px > 14.0 { unit } else { bar } as f32;
                let d = (m.x - q.from) / ruler.px;
                let near = |t: f32| (t / step).round().max(0.0) as u32 * step as u32;
                let c = if q.edge {
                    Chord { len: near(q.was.end() as f32 + d).max(q.was.t + step as u32) - q.was.t, ..q.was }
                } else if (d * ruler.px).abs() < 4.0 {
                    q.was
                } else {
                    Chord { t: near(q.was.t as f32 + d).min(1999 * bar), ..q.was }
                };
                self.p.chords.clone_from(&q.base);
                self.p.set_chord(c);
                if r.dragged() {
                    self.song.harmony.pull = Some(q);
                }
            }
        }
    }

    /// Меню выбора аккорда. Не закрывается сразу: аккорды перебирают на слух.
    pub fn chord_menu(&mut self, ui: &mut Ui) {
        let Some((at, t, len)) = self.song.harmony.menu else { return };
        let th = self.th();
        let bar = t / self.p.bar();
        let mut open = true;
        let popup = Popup::new(ui.scope_id().with("chord-menu"), ui.ctx().clone(), at, ui.layer_id()).kind(PopupKind::Menu);
        popup.close_behavior(PopupCloseBehavior::CloseOnClickOutside).open_bool(&mut open).show(|ui| {
            ui.set_width(348.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            let now = self.p.chords.iter().find(|c| c.t == t).copied();
            let place = |c: Chord| Chord { t, len: now.map_or(len, |x| x.len), ..c };
            menu_head(ui, &th, &t!("Bar {}: chords that fit the key", bar + 1));
            let own = self.p.key_chords();
            let names: Vec<String> = own.iter().map(Chord::name).collect();
            let same = |a: &Chord| now.is_some_and(|b| (a.root, a.kind) == (b.root, b.kind));
            if let Some(i) = keys(ui, &th, &names, |i| same(&own[i])) {
                self.put_chord(place(own[i]));
            }
            menu_head(ui, &th, "Any other chord");
            let roots: Vec<String> = NOTE_NAMES.iter().map(|n| n.to_string()).collect();
            if let Some(i) = keys(ui, &th, &roots, |i| now.is_some_and(|c| c.root as usize == i)) {
                self.put_chord(place(Chord { t, len, root: i as u8, kind: now.map_or(own[0].kind, |c| c.kind) }));
            }
            if let Some(i) = keys(ui, &th, &SHORT.map(String::from), |i| now.is_some_and(|c| c.kind as usize == i)) {
                self.put_chord(place(Chord { t, len, root: now.map_or(self.p.root, |c| c.root), kind: i as u8 }));
            }
            ui.separator();
            menu_head(ui, &th, "Progressions from here to the end");
            self.progression_rows(ui, bar);
            if now.is_some() {
                ui.separator();
                if item(ui, "Delete chord") {
                    self.p.chords.retain(|c| c.t != t);
                    ui.close();
                }
            }
        });
        if !open {
            self.song.harmony.menu = None;
        }
    }
}