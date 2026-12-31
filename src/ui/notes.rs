//! Вкладка «Ноты»: редактор мелодий, баса и аккордов.
use super::*;
use std::collections::BTreeSet;

const KEYW: f32 = 64.0;
const RULER: f32 = 22.0;

const LOW: u8 = 24;
const HIGH: u8 = 107;

/// Пределы масштаба: точек на тик. От паттерна в 64 такта целиком до одной доли на весь экран.
const FAR: f32 = 0.03;
const NEAR: f32 = 5.0;
/// Сколько свободных тактов всегда видно после конца паттерна.
const SPARE: u32 = 4;

const GRIDS: [(&str, u32); 6] = [("1/4", 96), ("1/8", 48), ("1/16", 24), ("1/32", 12), ("1/8 triplet", 32), ("1/16 triplet", 16)];

/// Что поставил мазок: место, главная нота и все ноты, которые он добавил сам.
type Smear = std::collections::BTreeMap<u32, (u8, Vec<u8>)>;

#[derive(Default)]
enum Drag {
    #[default]
    None,
    Move { tick: f32, key: i32, orig: Vec<(usize, Note)>, last: i32, copy: bool },
    /// Правый край: конец едет.
    Size { tick: f32, orig: Vec<(usize, Note)> },
    /// Левый край: начало едет, конец стоит.
    Trim { tick: f32, orig: Vec<(usize, Note)> },
    /// Скобка над выделением: вся группа сжимается или растягивается.
    Stretch { lo: u32, hi: u32, orig: Vec<(usize, Note)> },
    /// Нож: черта от точки нажатия.
    Cut(Pos2),
    /// Конец паттерна на линейке, внутри новое число тактов.
    End(u32),
    /// Нажали на пустое место. Щелчок поставит ноту, а протяжка нарисует ноты подряд или начнёт рамку.
    /// Внутри точка от начала поля и надо ли сохранить прежнее выделение.
    Wait(Vec2, bool),
    /// Рамка выделения, внутри то же самое.
    Frame(Vec2, bool),
    Vel,
    /// Ноты ложатся следом за мышью. Внутри прошлая точка (время и строка) и что уже поставил этот мазок.
    Paint { last: Option<(f32, f32)>, put: Smear },
    /// Правую кнопку нажали на пустом месте: щелчок откроет меню, а протяжка начнёт рамку.
    Lasso(Vec2, bool),
    Mute(bool),
    Keys(u32, u8),
    Erase,
}

/// Правка через буфер. Работает с выделенным, а если ничего не выделено, то со всеми нотами.
#[derive(Clone, Copy, PartialEq)]
pub enum Edit {
    Copy,
    Cut,
    Paste,
    Double,
    Fill,
    Slide,
    Delete,
}

pub const EDITS: [(Edit, &str, &str, &str); 7] = [
    (Edit::Copy, "Copy", "Ctrl+C", "Copies the selected notes, or all of them. Ctrl+C"),
    (Edit::Cut, "Cut", "Ctrl+X", "Copies the selected notes and removes them. Ctrl+X"),
    (Edit::Paste, "Paste", "Ctrl+V", "Puts the copied notes right after the selected ones. Ctrl+V"),
    (Edit::Double, "Duplicate", "Ctrl+D", "Repeats the selected notes right after themselves. If nothing is selected, repeats the whole melody. Ctrl+D"),
    (Edit::Fill, "Repeat to the end", "Ctrl+R", "Repeats the selected notes up to the end of the pattern. Ctrl+R"),
    (Edit::Slide, "Slide", "Alt+G", "The note before glides into the selected one. Press again for a slow slide, once more to remove it. Alt+G"),
    (Edit::Delete, "Delete", "Del", "Deletes the selected notes. Del"),
];

/// Что лежит на полоске у выделенного.
const AT_HAND: [Edit; 6] = [Edit::Copy, Edit::Cut, Edit::Paste, Edit::Double, Edit::Slide, Edit::Delete];

/// Имена и подсказки кнопок для полоски действий.
pub fn bar_names(list: &[Edit]) -> (Vec<&'static str>, Vec<&'static str>) {
    list.iter().filter_map(|e| EDITS.iter().find(|x| x.0 == *e)).map(|x| (x.1, x.3)).unzip()
}

/// Инструмент мыши.
#[derive(Clone, Copy, PartialEq)]
pub enum Hand {
    Draw,
    Paint,
    Select,
    Slice,
    Slide,
    Mute,
    Erase,
}

pub const HANDS: [(Hand, Icon, &str); 7] = [
    (Hand::Draw, Icon::Pencil, "Draw: click adds a note, hold and drag to paint many"),
    (Hand::Paint, Icon::Brush, "Paint: drag to fill the grid with notes"),
    (Hand::Select, Icon::Frame, "Select: drag a frame around notes"),
    (Hand::Slice, Icon::Knife, "Slice: click a note to cut it, or draw a line through several"),
    (Hand::Slide, Icon::Slide, "Slide: click a note and the one before it glides into it. Click again for a slow slide"),
    (Hand::Mute, Icon::Mute, "Mute: click a note to silence it"),
    (Hand::Erase, Icon::Eraser, "Erase: drag over notes to delete them"),
];

pub struct Roll {
    pub selected: BTreeSet<usize>,
    /// Группу выделили нарочно: щелчок мимо снимет выделение, а не поставит ноту.
    pub framed: bool,
    /// Куда вставить в следующий раз, если место указали мышью.
    at: Option<u32>,
    /// Открытое меню правой кнопки: точка на экране и время под ней.
    menu: Option<(Pos2, u32)>,
    ask: bool,
    pub hand: Hand,
    /// Ставить только ноты лада.
    pub in_scale: bool,
    /// Прокрутить к нотам при следующем показе.
    pub center: bool,
    pub grid: u32,
    /// Сколько звуков ставит один щелчок: 1, 3 или 4.
    pub stamp: usize,
    pub ghosts: bool,
    /// Точек на тик. Ноль значит показать паттерн целиком.
    ppt: f32,
    /// То же число, но каким оно было на экране.
    now: f32,
    /// Во сколько раз строки выше обычных.
    rows: f32,
    /// Прокрутка по горизонтали: какая есть и какая нужна в следующем кадре.
    off: f32,
    wide: f32,
    pub scroll: Option<f32>,
    /// Куда поле плавно едет за музыкой.
    pub glide: Option<f32>,
    /// Звучащее место было видно в прошлом кадре.
    pub heard: bool,
    /// Пианоролл идёт за песней из паттерна в паттерн.
    pub along: bool,
    /// Во время игры человек взялся за ноты: поле больше само не двигается.
    pub hands: bool,
    len: u32,
    drag: Drag,
    clip: Vec<Note>,
    /// Откуда скопировано: дорожка и паттерн.
    home: (u32, u32),
}

impl Roll {
    /// Показать паттерн целиком, с начала.
    pub fn whole(&mut self) {
        self.ppt = 0.0;
        self.scroll = Some(0.0);
    }
}

impl Default for Roll {
    fn default() -> Self {
        Self {
            selected: BTreeSet::new(),
            framed: false,
            at: None,
            menu: None,
            ask: false,
            hand: Hand::Draw,
            in_scale: true,
            center: true,
            grid: STEP,
            stamp: 1,
            ghosts: true,
            ppt: 0.0,
            now: 1.0,
            rows: 1.0,
            off: 0.0,
            wide: 0.0,
            scroll: None,
            glide: None,
            heard: false,
            along: false,
            hands: false,
            len: PPQ,
            drag: Drag::None,
            clip: vec![],
            home: (0, 0),
        }
    }
}

impl App {
    /// Конец самого длинного паттерна, в тиках.
    fn longest(&self) -> u32 {
        MAX_BARS * self.p.bar()
    }

    pub fn cur_notes(&mut self) -> Option<&mut Vec<Note>> {
        let id = self.p.tracks.get(self.sel)?.id;
        Some(self.p.parts.get_mut(self.part)?.notes.entry(id).or_default())
    }

    fn picked(&self) -> Vec<usize> {
        let n = self.p.tracks.get(self.sel).and_then(|t| self.p.parts[self.part].notes.get(&t.id)).map_or(0, Vec::len);
        if self.roll.selected.is_empty() { (0..n).collect() } else { self.roll.selected.iter().copied().filter(|i| *i < n).collect() }
    }

    pub fn notes_tab(&mut self, ui: &mut Ui) {
        let th = self.th();
        if self.p.tracks.is_empty() {
            label(ui, "Add an instrument on the left first", 14.0, th.dim);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            if self.set.advanced {
                self.hands(ui);
            } else {
                self.part_length(ui);
            }
            let now = GRIDS.iter().find(|g| g.1 == self.roll.grid).map_or("1/16", |g| g.0);
            let r = btn(ui, &th, &t!("Snap {}", tr(now)), Look::Menu);
            hint(&r, "The step that notes snap to. Smaller steps give finer rhythm");
            Popup::menu(&r).show(|ui| {
                ui.set_width(180.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                for (n, t) in GRIDS {
                    if choice(ui, &th, tr(n), self.roll.grid == t) {
                        self.roll.grid = t;
                        ui.close();
                    }
                }
            });
            const STAMPS: [usize; 3] = [1, 3, 4];
            let picked = seg(
                ui,
                &th,
                STAMPS.iter().position(|k| *k == self.roll.stamp).unwrap_or(0),
                &[
                    ("Note", "One click places one note"),
                    ("Triad", "One click places three notes that sound together"),
                    ("7th", "One click places four notes for a richer chord"),
                ],
            );
            if let Some(i) = picked {
                self.roll.stamp = STAMPS[i];
            }
            let r = btn(ui, &th, "Lock to key", Look::Lamp(self.roll.in_scale));
            hint(&r, "When lit, notes snap to the key of the track, so nothing sounds off");
            if r.clicked() {
                self.roll.in_scale = !self.roll.in_scale;
            }
            let r = btn(ui, &th, "Generate", Look::Menu);
            hint(&r, "Writes an idea in the key of the track. Press again for another one");
            Popup::menu(&r).show(|ui| self.idea_menu(ui));
            if self.set.advanced {
                // Кнопка и значок рядом с ней переходят на новую строку вместе.
                let name = ui.painter().layout_no_wrap(tr("Hum a melody").to_string(), font(13.5), th.text);
                if ui.available_size_before_wrap().x < name.size().x + 96.0 {
                    ui.end_row();
                }
                self.hum_button(ui);
                let r = btn(ui, &th, "Tools", Look::Menu);
                hint(&r, "Works on the selected notes, or on all of them if nothing is selected");
                Popup::menu(&r).show(|ui| self.tools_menu(ui));
                self.zoom_box(ui, false);
            } else {
                self.zoom_box(ui, true);
            }
        });
        if !self.set.advanced {
            // Второй ряд: чем трогать ноты, что с ними сделать и насколько близко смотреть.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                self.hands(ui);
                // В узком окне остаются три главные кнопки, все остальные есть в меню рядом.
                let tight = ui.available_width() < 760.0;
                for (e, name, _, tip) in EDITS.into_iter().filter(|e| !tight || matches!(e.0, Edit::Copy | Edit::Paste | Edit::Double)) {
                    let r = btn(ui, &th, name, Look::Key);
                    hint(&r, tip);
                    if r.clicked() {
                        self.roll_edit(e);
                    }
                }
                let r = btn(ui, &th, "Edit", Look::Menu);
                hint(&r, "Works on the selected notes, or on all of them if nothing is selected");
                Popup::menu(&r).show(|ui| self.tools_menu(ui));
            });
        }
        let vh = self.lane_h();
        let size = ui.available_size();
        let ticks = self.p.parts[self.part].ticks(self.p.bar());
        // По умолчанию паттерн виден целиком, и справа остаётся полоска свободного места.
        let fit = ((size.x - KEYW - 16.0) / (ticks as f32 * 1.12)).clamp(FAR, NEAR);
        let ppt = if self.roll.ppt > 0.0 { self.roll.ppt } else { fit };
        self.roll.now = ppt;
        let rh = (if self.set.advanced { 14.0 } else { 17.0 } * self.roll.rows).round();
        let span = (ticks + SPARE * self.p.bar()).min(self.longest());
        let full = vec2(KEYW + span as f32 * ppt, RULER + (HIGH - LOW + 1) as f32 * rh + vh);
        let mut area = ScrollArea::both().id_salt("roll").auto_shrink([false, false]);
        if let Some(x) = self.roll.scroll.take() {
            area = area.horizontal_scroll_offset(x.max(0.0));
        }
        if std::mem::take(&mut self.roll.center) {
            let id = self.p.tracks[self.sel].id;
            let home = self.p.tracks[self.sel].inst.home_key() as f32;
            let v = self.p.parts[self.part].notes.get(&id).filter(|v| !v.is_empty());
            let mid = v.map_or(home, |v| v.iter().map(|n| n.key as f32).sum::<f32>() / v.len() as f32);
            area = area.vertical_scroll_offset(((HIGH as f32 - mid) * rh - (size.y - vh - RULER) / 2.0).max(0.0));
        }
        let out = area.show(ui, |ui| {
            let (rect, r) = ui.allocate_exact_size(vec2(full.x.max(ui.available_width()), full.y), Sense::click_and_drag());
            self.canvas(ui, rect, r, ppt, rh);
        });
        self.roll.off = out.state.clamped_offset().x;
        self.roll.wide = out.inner_rect.width() - KEYW;
    }

    /// Масштаб времени: шире, уже, паттерн целиком.
    fn zoom_box(&mut self, ui: &mut Ui, slider: bool) {
        let th = self.th();
        ui.allocate_ui_with_layout(vec2(if slider { 212.0 } else { 130.0 }, CTL), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if icon_btn(ui, &th, Icon::Minus, 24.0, false, "Zoom out: more bars on the screen. Ctrl+wheel").clicked() {
                self.zoom_roll(self.roll.now / 1.35, 0.0);
            }
            if slider {
                ui.spacing_mut().slider_width = 72.0;
                let mut v = self.roll.now;
                let r = ui.add(Slider::new(&mut v, FAR..=NEAR).logarithmic(true).show_value(false));
                hint(&r, "Zooms the timeline");
                if r.changed() {
                    self.zoom_roll(v, 0.0);
                }
            }
            if icon_btn(ui, &th, Icon::Plus, 24.0, false, "Zoom in: fewer bars, bigger notes. Ctrl+wheel").clicked() {
                self.zoom_roll(self.roll.now * 1.35, 0.0);
            }
            let r = btn(ui, &th, "Fit", Look::Key);
            hint(&r, "Shows the whole pattern");
            if r.clicked() {
                self.roll.ppt = 0.0;
                self.roll.rows = 1.0;
                self.roll.scroll = Some(0.0);
            }
        });
    }

    /// Меняет масштаб так, чтобы время в точке `at` от левого края поля осталось на месте.
    fn zoom_roll(&mut self, ppt: f32, at: f32) {
        let t = (self.roll.off + at) / self.roll.now;
        self.roll.ppt = ppt.clamp(FAR, NEAR);
        self.roll.scroll = Some(t * self.roll.ppt - at);
        self.roll.now = self.roll.ppt;
        self.roll.off = (t * self.roll.ppt - at).max(0.0);
    }

    /// Паттерн удлиняется сам, если музыка вышла за его конец.
    fn grow(&mut self, need: u32) {
        let bars = need.div_ceil(self.p.bar()).min(MAX_BARS);
        if bars > self.p.parts[self.part].bars {
            // Масштаб остаётся прежним, иначе ноты прыгнут под рукой.
            self.roll.ppt = self.roll.now;
            self.set_bars(bars);
            self.note(t!("The pattern is now {} bars long", bars), false);
        }
    }

    /// Высота полосы под нотами.
    fn lane_h(&self) -> f32 {
        if self.set.advanced { 58.0 } else { 74.0 }
    }

    /// Инструменты мыши значками.
    fn hands(&mut self, ui: &mut Ui) {
        let th = self.th();
        let (rect, _) = ui.allocate_exact_size(vec2(HANDS.len() as f32 * 28.0 + 4.0, CTL), Sense::hover());
        ui.painter().rect(rect, 6, th.well, Stroke::new(1.0, th.line), StrokeKind::Inside);
        for (k, (hand, i, tip)) in HANDS.into_iter().enumerate() {
            let b = Rect::from_min_size(rect.min + vec2(2.0 + k as f32 * 28.0, 2.0), vec2(28.0, CTL - 4.0));
            let r = ui.interact(b, ui.scope_id().with(("hand", k)), Sense::click());
            let on_ = self.roll.hand == hand;
            if on_ {
                ui.painter().rect(b, 4, th.key, Stroke::new(1.0, mix(th.key, th.text, 0.12)), StrokeKind::Inside);
            }
            icon(ui.painter(), i, b.center(), if on_ || r.hovered() { th.text } else { th.mute });
            r.widget_info(|| WidgetInfo::selected(Role::Button, true, on_, tip));
            mark(ui.ctx(), &format!("hand {k}"), b);
            hint(&r, tip);
            if r.clicked() {
                self.roll.hand = hand;
            }
        }
    }

    /// Все инструменты правки с сочетаниями клавиш.
    fn tools_menu(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.set_width(250.0);
        ScrollArea::vertical().max_height(430.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            menu_head(ui, &th, "Clipboard");
            for (e, name, keys, _) in EDITS {
                if item_key(ui, name, keys) {
                    self.roll_edit(e);
                    ui.close();
                }
            }
            let mut group = "";
            for x in &edit::TOOLS {
                if x.group != group {
                    group = x.group;
                    menu_head(ui, &th, group);
                }
                if item_key(ui, x.name, x.keys) {
                    self.roll_op(x.op);
                    ui.close();
                }
            }
            menu_head(ui, &th, "Key");
            if item(ui, "Move to key") {
                let snap: Vec<u8> = (0..128u8).map(|k| self.p.snap_key(k)).collect();
                let picked = self.picked();
                if let Some(v) = self.cur_notes() {
                    picked.iter().for_each(|i| v[*i].key = snap[v[*i].key as usize]);
                }
                ui.close();
            }
            ui.separator();
            if choice(ui, &th, tr("Show notes of other tracks"), self.roll.ghosts) {
                self.roll.ghosts = !self.roll.ghosts;
            }
            ui.separator();
            if item(ui, "Delete all notes") {
                if let Some(v) = self.cur_notes() {
                    v.clear();
                }
                self.roll.selected.clear();
                ui.close();
            }
        });
    }

    /// Правка отмеченных нот, а если ничего не отмечено, то всех.
    pub fn roll_op(&mut self, op: edit::Op) {
        let picked = self.picked();
        let all = self.roll.selected.is_empty();
        let (ticks, bar) = (self.p.parts[self.part].ticks(self.p.bar()), self.p.bar());
        // Растянутым вдвое нотам нужно место, паттерн подрастёт за ними.
        let (grid, end) = (self.roll.grid, if op == edit::Op::Stretch { self.longest() } else { ticks });
        let mut rng = crate::dsp::Rng(self.rng.bits() | 1);
        let Some(v) = self.cur_notes() else { return };
        let now = edit::apply(op, v, &picked, grid, end, bar, &mut rng);
        let need = now.iter().map(|i| v[*i].t + 1).max().unwrap_or(0);
        self.roll.selected = if all { BTreeSet::new() } else { now.into_iter().collect() };
        self.grow(need);
    }

    fn idea_menu(&mut self, ui: &mut Ui) {
        ui.set_width(180.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        let bars = self.p.parts[self.part].bars;
        let mut set = None;
        if item(ui, "Melody") {
            let prog = styles::random_prog(&self.p, &mut self.rng);
            let home = self.p.tracks[self.sel].inst.home_key() + 12;
            set = Some(styles::melody(&self.p, &prog, bars, home, &mut self.rng));
        }
        if item(ui, "Chords") {
            set = Some(styles::random_chords(&self.p, bars, &mut self.rng));
        }
        if item(ui, "Bass") {
            set = Some(styles::random_bass(&self.p, bars, &mut self.rng));
        }
        if let (Some(v), Some(n)) = (set, self.cur_notes()) {
            *n = v;
            self.roll.selected.clear();
            self.roll.center = true;
            ui.close();
            if !self.playing() {
                self.set_song_mode(false);
                self.play_from(0.0);
            }
        }
    }

    /// По кругу: быстрый слайд, медленный, без слайда. Все отмеченные ноты получают одно и то же.
    fn slide_notes(&mut self, picked: &[usize]) {
        let ticks = self.p.parts[self.part].ticks(self.p.bar());
        let Some(v) = self.cur_notes() else { return };
        let Some(now) = picked.iter().filter_map(|i| v.get(*i)).map(|n| n.slide).max() else { return };
        let next = (now + 1) % 3;
        for i in picked {
            if let Some(n) = v.get_mut(*i) {
                n.slide = next;
            }
        }
        let roles = crate::slide::roles(v, ticks);
        let works = picked.iter().any(|i| matches!(roles.get(*i), Some(crate::slide::Role::Rider { .. })));
        let drum = self.p.tracks[self.sel].inst.kind == InstKind::Drum;
        let say = match next {
            0 => "The slide is removed",
            _ if drum => "Drums do not slide. Use a bass or a melody",
            _ if !works => "Nothing to slide from: put another note right before this one",
            1 => "Quick slide: the note before glides into this one",
            _ => "Slow slide: the pitch glides over the whole note",
        };
        self.note(tr(say), next > 0 && (drum || !works));
    }

    /// Копирование, вставка и повторы. Если копии не помещаются, паттерн удлиняется.
    pub fn roll_edit(&mut self, e: Edit) {
        if e == Edit::Slide {
            if self.roll.selected.is_empty() {
                self.note(tr("Select the notes first: hold the left button and drag a frame around them"), true);
            } else {
                let picked = self.picked();
                self.slide_notes(&picked);
            }
            return;
        }
        let Some(id) = self.p.tracks.get(self.sel).map(|t| t.id) else { return };
        let (part, ticks) = (self.p.parts[self.part].id, self.p.parts[self.part].ticks(self.p.bar()));
        let (longest, meter) = (self.longest(), self.p.meter());
        let chosen = !self.roll.selected.is_empty();
        // Удалить всё одной случайной кнопкой нельзя: для этого есть отдельный пункт меню.
        let picked = if e == Edit::Delete && !chosen { vec![] } else { self.picked() };
        let here = self.roll.at.take();
        let grid = self.roll.grid;
        let home = std::mem::replace(&mut self.roll.home, (id, part));
        let mut clip = std::mem::take(&mut self.roll.clip);
        let Some(v) = self.cur_notes() else { return };
        let notes: Vec<Note> = picked.iter().map(|i| v[*i]).collect();
        let mut now: Vec<usize> = vec![];
        let mut say = "";
        match e {
            Edit::Slide => {}
            Edit::Copy | Edit::Cut => {
                if notes.is_empty() { say = "There are no notes here yet" } else { clip = notes.clone() }
            }
            Edit::Paste if clip.is_empty() => say = "Copy some notes first",
            Edit::Paste => {
                let at = |v: &[Note], p: u32| v.iter().map(|n| n.t).min().unwrap_or(0) / p * p;
                let p = edit::period(&clip, meter);
                // После выделенного. Без выделения: рядом с оригиналом или на то же место в другом паттерне.
                let to = if chosen {
                    let q = edit::period(&notes, meter);
                    at(&notes, q) + q
                } else if home == (id, part) {
                    at(&clip, p) + p
                } else {
                    at(&clip, p)
                };
                // Место указали мышью: первая нота встаёт ровно туда.
                let (from, to) = here.map_or((at(&clip, p), to), |t| (at(&clip, grid), t));
                let add = clip.iter().map(|n| Note { t: n.t - from + to, ..*n }).filter(|n| n.t < longest);
                let first = v.len();
                v.extend(add);
                now = (first..v.len()).collect();
            }
            Edit::Double | Edit::Fill if notes.is_empty() => say = "There are no notes here yet",
            Edit::Double => {
                let step = if chosen { edit::period(&notes, meter) } else { ticks };
                now = edit::repeat(v, &picked, step, longest, 1);
            }
            Edit::Fill => {
                now = edit::repeat(v, &picked, edit::period(&notes, meter), ticks, u32::MAX);
                if now.is_empty() {
                    say = "No room to repeat. Make the pattern longer first";
                }
            }
            Edit::Delete => {
                if notes.is_empty() {
                    say = "Select the notes first: hold the left button and drag a frame around them";
                }
            }
        }
        if matches!(e, Edit::Cut | Edit::Delete) {
            let mut i = 0;
            v.retain(|_| {
                i += 1;
                !picked.contains(&(i - 1))
            });
        }
        let wanted = !now.is_empty();
        now = edit::untangle(v, &now);
        let (first, last) = (now.iter().map(|i| v[*i].t).min().unwrap_or(0), now.iter().map(|i| v[*i].t + 1).max().unwrap_or(0));
        self.roll.clip = clip;
        if matches!(e, Edit::Paste | Edit::Double) && !wanted && say.is_empty() {
            say = "The longest pattern is 64 bars";
        }
        match e {
            Edit::Copy => {}
            // Повторы без выделения не выделяем: следующий щелчок снова удвоит всё.
            Edit::Double if !chosen => {}
            _ if say.is_empty() => {
                self.roll.selected = now.into_iter().collect();
                self.roll.framed = true;
            }
            _ => {}
        }
        if e == Edit::Copy && say.is_empty() {
            self.note(t!("Notes copied: {}. Paste puts them right after, then drag them anywhere", notes.len()), false);
        }
        if wanted {
            self.grow(last);
            // Копия ушла за правый край: показываем её.
            let x = first as f32 * self.roll.now;
            if x > self.roll.off + self.roll.wide * 0.9 {
                self.roll.scroll = Some(x - self.roll.wide * 0.3);
            }
        }
        if !say.is_empty() {
            self.note(tr(say), true);
        }
    }

    pub fn roll_key(&mut self, k: Key, m: Modifiers) {
        let e = match k {
            Key::C if m.command => Edit::Copy,
            Key::X if m.command => Edit::Cut,
            Key::V if m.command => Edit::Paste,
            Key::D | Key::B if m.command => Edit::Double,
            Key::R if m.command => Edit::Fill,
            Key::Delete | Key::Backspace => Edit::Delete,
            _ => return self.nudge(k, m),
        };
        self.roll_edit(e);
    }

    /// Стрелки: двигают выделенные ноты, а с Shift меняют октаву или длину.
    fn nudge(&mut self, k: Key, m: Modifiers) {
        let (grid, in_scale, sel) = (self.roll.grid, self.roll.in_scale, self.sel);
        let proj = self.p.clone();
        let mut pick = self.roll.selected.clone();
        let mut sound = None;
        let mut need = 0;
        let longest = self.longest();
        let Some(v) = self.cur_notes() else { return };
        pick.retain(|i| *i < v.len());
        match k {
            Key::A => pick = (0..v.len()).collect(),
            Key::ArrowLeft | Key::ArrowRight if m.shift => {
                for i in &pick {
                    let n = &mut v[*i];
                    n.len = if k == Key::ArrowRight { (n.len + grid).min(longest - n.t) } else { n.len.saturating_sub(grid).max(grid.min(n.len)) };
                    need = need.max(n.t + n.len);
                }
            }
            Key::ArrowUp | Key::ArrowDown => {
                let d = if k == Key::ArrowUp { 1 } else { -1 };
                for i in &pick {
                    let n = &mut v[*i];
                    let key = if m.shift {
                        n.key as i32 + 12 * d
                    } else if in_scale {
                        proj.scale_step(n.key, d) as i32
                    } else {
                        n.key as i32 + d
                    };
                    if (LOW as i32..=HIGH as i32).contains(&key) {
                        n.key = key as u8;
                    }
                    sound = Some(n.key);
                }
            }
            Key::ArrowLeft | Key::ArrowRight => {
                let ok = pick.iter().all(|i| if k == Key::ArrowLeft { v[*i].t >= grid } else { v[*i].t + grid < longest });
                if ok {
                    for i in &pick {
                        v[*i].t = if k == Key::ArrowLeft { v[*i].t - grid } else { v[*i].t + grid };
                        need = need.max(v[*i].t + 1);
                    }
                }
            }
            _ => {}
        }
        self.roll.selected = pick;
        self.roll.framed |= k == Key::A;
        self.grow(need);
        if let (Some(key), false) = (sound, self.playing()) {
            self.preview(sel, key, 0.8);
        }
    }

    fn canvas(&mut self, ui: &mut Ui, rect: Rect, r: Response, ppt: f32, rh: f32) {
        let th = self.th();
        let view = ui.clip_rect();
        let p = ui.painter_at(view);
        let meter = self.p.meter();
        let (bar, beat, unit, longest) = (meter.bar(), meter.beat(), meter.unit, self.longest());
        let ticks = self.p.parts[self.part].ticks(bar);
        let id = self.p.tracks[self.sel].id;
        let color = col(self.p.tracks[self.sel].color);
        let (gx, gy) = (rect.left() + KEYW, rect.top() + RULER);
        let x_of = |t: f32| gx + t * ppt;
        let y_of = |k: i32| gy + (HIGH as i32 - k) as f32 * rh;
        let vh = self.lane_h();
        let lane = if self.set.advanced { self.pro.lane.min(2) } else { 0 };
        let hand = self.roll.hand;
        let field = Rect::from_min_max(pos2(view.left() + KEYW, view.top() + RULER), pos2(view.right(), view.bottom() - vh));

        // Строки: ноты лада светлее, тоника подсвечена.
        for k in LOW..=HIGH {
            let row = Rect::from_min_size(pos2(field.left(), y_of(k as i32)), vec2(field.width(), rh - 1.0));
            if !row.intersects(field) {
                continue;
            }
            let c = if k % 12 == self.p.root {
                mix(th.panel, th.key, 0.75)
            } else if self.p.in_scale(k) {
                mix(th.well, th.card, 0.75)
            } else {
                th.well
            };
            p.rect_filled(row, 0, c);
        }
        let g = self.roll.grid;
        // Рисуем только видимый кусок. При мелком масштабе частые линии сливаются, их пропускаем.
        let first = ((field.left() - gx) / ppt).max(0.0) as u32;
        let last = (((field.right() - gx) / ppt).max(0.0) as u32 + 1).min(longest);
        let dense = |step: u32| step as f32 * ppt < 6.0;
        for t in (first / bar * bar..=last).step_by(g.min(unit) as usize) {
            let x = x_of(t as f32);
            // Крупная сетка в 6/8 не делит волну ровно, поэтому линии долей рисуются всегда.
            if t % g != 0 && t % beat != 0 || x < field.left() || dense(g) && t % beat != 0 || dense(beat) && t % bar != 0 || dense(bar) && t % (bar * 4) != 0 {
                continue;
            }
            let s = if t % bar == 0 {
                Stroke::new(1.0, mix(th.line, th.text, 0.4))
            } else if t % beat == 0 {
                Stroke::new(1.0, th.line)
            } else {
                Stroke::new(1.0, alpha(th.line, 0.4))
            };
            p.vline(x, field.y_range(), s);
        }
        let pf = p.with_clip_rect(field);
        // За концом паттерна поле бледнее, но писать там можно.
        let stop = x_of(match self.roll.drag {
            Drag::End(bars) => bars * bar,
            _ => ticks,
        } as f32);
        if stop < field.right() {
            pf.rect_filled(Rect::from_min_max(pos2(stop.max(field.left()), field.top()), field.max), 0, alpha(th.panel, 0.62));
            let room = field.right() - stop.max(field.left()) - 24.0;
            if room > 110.0 && ticks < longest {
                let text = fit(&p, tr("Free space: a note placed here makes the pattern longer"), font(12.0), room);
                pf.text(pos2(stop.max(field.left()) + 12.0, field.top() + 14.0), Align2::LEFT_CENTER, text, font(12.0), th.mute);
            }
        }
        pf.vline(stop, field.y_range(), Stroke::new(1.5, mix(th.line, th.text, 0.6)));
        if self.roll.ghosts {
            for t in self.p.tracks.iter().filter(|t| t.id != id && !matches!(t.inst.kind, InstKind::Drum | InstKind::Sampler)) {
                for n in self.p.parts[self.part].notes.get(&t.id).into_iter().flatten() {
                    let b = Rect::from_min_size(pos2(x_of(n.t as f32), y_of(n.key as i32) + 5.0), vec2(n.len as f32 * ppt - 1.0, rh - 11.0));
                    pf.rect_filled(b, 1, alpha(col(t.color), 0.3));
                }
            }
        }

        // ---------- Мышь ----------
        let (ptr, mods) = ui.input(|i| (i.pointer.clone(), i.modifiers));
        let m = ptr.interact_pos().unwrap_or_default();
        let tick = ((m.x - gx) / ppt).max(0.0);
        let key = HIGH as i32 - ((m.y - gy) / rh).floor() as i32;
        let hot = r.contains_pointer() && view.contains(m);
        let in_scale = self.roll.in_scale;
        // Скобка над выделенной группой: за её правый край группа тянется целиком.
        let brace = |v: &[Note], s: &BTreeSet<usize>| {
            let own = || s.iter().filter_map(|i| v.get(*i));
            if own().count() < 2 {
                return None;
            }
            Some((own().map(|n| n.t).min()?, own().map(|n| n.t + n.len).max()?))
        };
        // В режиме «Держать лад» щелчок мимо лада ставит ноту на соседнюю строку. Если там уже есть нота, берём её.
        let near = if in_scale && (0..128).contains(&key) { self.p.snap_key(key as u8) as i32 } else { key };
        let hit = |v: &Vec<Note>| {
            let at = |k: i32| v.iter().rposition(|n| n.key as i32 == k && tick >= n.t as f32 && tick < (n.t + n.len) as f32 + 2.0 / ppt);
            at(key).or_else(|| at(near))
        };
        let notes = self.p.parts[self.part].notes.get(&id).cloned().unwrap_or_default();
        // Правый край ноты: 1, левый: -1, середина: 0.
        let side = |n: &Note| {
            let near = (9.0 / ppt).min(n.len as f32 * 0.3);
            if (n.t + n.len) as f32 - tick < near { 1 } else if tick - (n.t as f32) < near * 0.8 { -1 } else { 0 }
        };
        let group = brace(&notes, &self.roll.selected);
        // Полоска действий висит у выделенной группы, пока ничего не тянут.
        let (names, tips) = bar_names(&AT_HAND);
        let strip = (self.roll.framed && self.roll.menu.is_none() && matches!(self.roll.drag, Drag::None))
            .then(|| self.roll.selected.iter().filter_map(|i| notes.get(*i)).map(|n| Rect::from_min_size(pos2(x_of(n.t as f32), y_of(n.key as i32)), vec2(n.len as f32 * ppt, rh))).reduce(|a, b| a.union(b)))
            .flatten()
            .and_then(|b| bar_place(&p, b, field, &names, false));
        let hot = hot && self.roll.menu.is_none() && !strip.is_some_and(|b| b.contains(m));
        let on_ruler = hot && m.x > field.left() && m.y < field.top();
        let on_brace = on_ruler && m.y > view.top() + RULER * 0.45 && group.is_some_and(|q| (m.x - x_of(q.1 as f32)).abs() < 9.0);
        let on_stop = on_ruler && !on_brace && (m.x - stop).abs() < 9.0;
        if on_brace || on_stop || matches!(self.roll.drag, Drag::End(_) | Drag::Stretch { .. }) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if hot && field.contains(m) && matches!(self.roll.drag, Drag::None) {
            match hit(&notes) {
                _ if matches!(hand, Hand::Paint | Hand::Slice | Hand::Slide | Hand::Mute | Hand::Erase) => ui.ctx().set_cursor_icon(CursorIcon::Crosshair),
                Some(i) if side(&notes[i]) != 0 => ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal),
                Some(_) => ui.ctx().set_cursor_icon(CursorIcon::Grab),
                None => ui.ctx().set_cursor_icon(CursorIcon::Crosshair),
            }
        }
        if hot && ptr.primary_pressed() {
            if m.x < view.left() + KEYW && m.y > field.top() && m.y < field.bottom() {
                let k = key.clamp(LOW as i32, HIGH as i32) as u8;
                self.send(Cmd::NoteOn(id, k, 0.85));
                self.roll.drag = Drag::Keys(id, k);
            } else if m.y > view.bottom() - vh {
                self.roll.drag = Drag::Vel;
            } else if on_brace {
                let (lo, hi) = group.unwrap_or_default();
                let orig = self.roll.selected.iter().filter_map(|i| notes.get(*i).map(|n| (*i, *n))).collect();
                self.roll.drag = Drag::Stretch { lo, hi, orig };
            } else if on_stop {
                self.roll.drag = Drag::End(ticks / bar);
            } else if m.y < field.top() {
                let t = (tick as u32 / g * g).min(ticks - 1) as f64;
                self.set_song_mode(false);
                self.cursor = t;
                if self.playing() { self.play_from(t) } else { self.send(Cmd::Seek(t)) }
            } else if field.contains(m) && hand == Hand::Paint {
                self.roll.selected.clear();
                self.roll.drag = Drag::Paint { last: None, put: Default::default() };
            } else if field.contains(m) && hand == Hand::Erase {
                self.roll.drag = Drag::Erase;
            } else if field.contains(m) && hand == Hand::Mute {
                if let Some(i) = hit(&notes) {
                    self.roll.drag = Drag::Mute(!notes[i].mute);
                }
            } else if field.contains(m) && hand == Hand::Slice {
                self.roll.drag = Drag::Cut(m);
            } else if field.contains(m) {
                match hit(&notes) {
                    Some(i) if hand == Hand::Slide => {
                        let all = self.roll.framed && self.roll.selected.contains(&i);
                        let picked = if all { self.picked() } else { vec![i] };
                        self.slide_notes(&picked);
                    }
                    Some(i) => self.press(id, &notes, i, tick, key, mods, side),
                    None => self.roll.drag = Drag::Wait(m - rect.min, mods.shift || mods.command),
                }
            }
        }
        if hot && ptr.secondary_pressed() && field.contains(m) {
            // Правая кнопка стирает ноту, а на выделенной группе и на пустом месте открывает меню.
            let on_group = hit(&notes).is_some_and(|i| self.roll.framed && self.roll.selected.contains(&i));
            self.roll.ask = on_group || hit(&notes).is_none();
            self.roll.drag = match hit(&notes) {
                None => Drag::Lasso(m - rect.min, mods.shift || mods.command),
                Some(_) if !on_group => Drag::Erase,
                Some(_) => Drag::None,
            };
        }
        if hot && r.secondary_clicked() && self.roll.ask {
            self.roll.menu = Some((m, (tick as u32 / g * g).min(longest - 1)));
        }
        // Левая кнопка рисует, правая выделяет. С Shift, Ctrl и рамкой в руке выделяет и левая.
        let mut from_here = None;
        if let Drag::Wait(from, keep) | Drag::Lasso(from, keep) = self.roll.drag {
            if (m - (rect.min + from)).length() > 5.0 {
                if matches!(self.roll.drag, Drag::Wait(_, false)) && hand == Hand::Draw {
                    self.roll.selected.clear();
                    self.roll.framed = false;
                    self.roll.drag = Drag::Paint { last: None, put: Default::default() };
                    from_here = Some(rect.min + from);
                } else {
                    self.roll.ask = false;
                    self.roll.drag = Drag::Frame(from, keep);
                }
            }
        }
        let mut sound = None;
        if let Drag::Paint { last, put } = &mut self.roll.drag {
            let (mut last, mut put) = (last.take(), std::mem::take(put));
            for q in from_here.into_iter().chain([m]) {
                if !field.contains(q) {
                    last = None;
                    continue;
                }
                let now = (((q.x - gx) / ppt).max(0.0), (q.y - gy) / rh);
                let was = last.replace(now);
                let (a, b) = (was.unwrap_or(now).0 as u32 / g, now.0 as u32 / g);
                // Быстрая мышь перескакивает клетки: проходим весь её путь.
                let n = a.abs_diff(b);
                for i in n.min(was.is_some() as u32)..=n {
                    let t = (if b >= a { a + i } else { a - i }) * g;
                    let row = if n == 0 { now.1 } else { lerp(was.unwrap_or(now).1..=now.1, i as f32 / n as f32) };
                    sound = self.brush(id, &mut put, t, HIGH as i32 - row.floor() as i32).or(sound);
                }
            }
            self.roll.drag = Drag::Paint { last, put };
        }
        let snap = |t: f32| (t / g as f32).round() as i64 * g as i64;
        match &mut self.roll.drag {
            Drag::Move { tick: t0, key: k0, orig, last, .. } => {
                let dt = snap(tick - *t0);
                let dk = key - *k0;
                let low = orig.iter().map(|o| o.1.t as i64).min().unwrap_or(0);
                let dt = dt.max(-low);
                // В ладу вся группа едет на одно число ступеней, и мелодия сохраняет форму.
                let row = |k: i32| k.clamp(LOW as i32, HIGH as i32) as u8;
                let steps = self.p.steps_between(row(*k0), row(key));
                let keys: Vec<u8> = orig
                    .iter()
                    .map(|(_, o)| match (in_scale, dk, steps) {
                        (_, 0, _) | (true, _, 0) => o.key,
                        (true, ..) => row(self.p.scale_step(o.key, steps) as i32),
                        _ => row(o.key as i32 + dk),
                    })
                    .collect();
                if let Some(v) = self.p.parts[self.part].notes.get_mut(&id) {
                    for ((i, o), key) in orig.iter().zip(keys) {
                        let Some(n) = v.get_mut(*i) else { continue };
                        n.t = (o.t as i64 + dt).clamp(0, longest as i64 - 1) as u32;
                        n.key = key;
                    }
                    if dk != *last {
                        *last = dk;
                        sound = orig.first().and_then(|o| v.get(o.0)).map(|n| n.key);
                    }
                }
            }
            Drag::Size { tick: t0, orig } => {
                let dt = snap(tick - *t0);
                if let Some(v) = self.p.parts[self.part].notes.get_mut(&id) {
                    for (i, o) in orig.iter() {
                        let Some(n) = v.get_mut(*i) else { continue };
                        // Новая длина встаёт в сетку, даже если старая была неровной.
                        let stop = ((o.t + o.len) as i64 + dt + g as i64 / 2) / g as i64 * g as i64;
                        let stop = if dt == 0 { (o.t + o.len) as i64 } else { stop };
                        n.len = (stop - n.t as i64).clamp(g.min(o.len) as i64, (longest - n.t).max(g) as i64) as u32;
                        self.roll.len = n.len;
                    }
                }
            }
            Drag::Trim { tick: t0, orig } => {
                let dt = snap(tick - *t0);
                if let Some(v) = self.p.parts[self.part].notes.get_mut(&id) {
                    for (i, o) in orig.iter() {
                        let Some(n) = v.get_mut(*i) else { continue };
                        let stop = (o.t + o.len) as i64;
                        n.t = (o.t as i64 + dt).clamp(0, stop - g.min(o.len) as i64) as u32;
                        n.len = stop as u32 - n.t;
                    }
                }
            }
            Drag::Stretch { lo, hi, orig } => {
                let stop = snap(tick).clamp((*lo + g) as i64, longest as i64) as f32;
                let k = (stop - *lo as f32) / (*hi - *lo).max(1) as f32;
                if let Some(v) = self.p.parts[self.part].notes.get_mut(&id) {
                    for (i, o) in orig.iter() {
                        let Some(n) = v.get_mut(*i) else { continue };
                        n.t = (*lo + ((o.t - *lo) as f32 * k).round() as u32).min(longest - 1);
                        n.len = ((o.len as f32 * k).round() as u32).clamp(1, longest - n.t);
                    }
                }
            }
            Drag::End(bars) => *bars = ((tick / bar as f32).round() as u32).clamp(1, MAX_BARS),
            Drag::Mute(on_) => {
                if let Some(v) = self.p.parts[self.part].notes.get_mut(&id) {
                    if let Some(i) = hit(v) {
                        v[i].mute = *on_;
                    }
                }
            }
            Drag::Vel => {
                let f = ((view.bottom() - 6.0 - m.y) / (vh - 16.0)).clamp(0.0, 1.0);
                if let Some(v) = self.p.parts[self.part].notes.get_mut(&id) {
                    let sel = &self.roll.selected;
                    for (i, n) in v.iter_mut().enumerate() {
                        let near = (x_of(n.t as f32) + 4.0 - m.x).abs() < 7.0;
                        if near && (sel.is_empty() || sel.contains(&i)) {
                            beats::lane_set(n, lane, f, mods.shift);
                        }
                    }
                }
            }
            Drag::Erase => {
                if let Some(v) = self.p.parts[self.part].notes.get_mut(&id) {
                    if let Some(i) = hit(v) {
                        v.remove(i);
                        self.roll.selected.clear();
                    }
                }
            }
            Drag::Keys(tid, k) => {
                let now = key.clamp(LOW as i32, HIGH as i32) as u8;
                if now != *k {
                    let (tid, old) = (*tid, *k);
                    *k = now;
                    self.send(Cmd::NoteOff(tid, old));
                    self.send(Cmd::NoteOn(tid, now, 0.85));
                }
            }
            _ => {}
        }
        if !ptr.any_down() {
            match std::mem::take(&mut self.roll.drag) {
                Drag::Wait(_, true) => {}
                Drag::Wait(..) if hand == Hand::Select || self.roll.framed && !self.roll.selected.is_empty() => {
                    self.roll.selected.clear();
                    self.roll.framed = false;
                }
                Drag::Wait(..) => {
                    self.place(id, tick, key);
                    if hand == Hand::Slide {
                        let picked = self.picked();
                        self.slide_notes(&picked);
                    }
                }
                Drag::Frame(from, keep) => {
                    let f = Rect::from_two_pos(rect.min + from, m);
                    let picked = notes.iter().enumerate().filter(|(_, n)| {
                        let b = Rect::from_min_size(pos2(x_of(n.t as f32), y_of(n.key as i32)), vec2(n.len as f32 * ppt, rh));
                        b.intersects(f)
                    });
                    if !keep {
                        self.roll.selected.clear();
                    }
                    self.roll.selected.extend(picked.map(|x| x.0));
                    self.roll.framed = !self.roll.selected.is_empty();
                }
                Drag::Keys(tid, k) => self.send(Cmd::NoteOff(tid, k)),
                Drag::End(bars) => self.set_bars(bars),
                Drag::Cut(from) => {
                    let k = HIGH as i32 - ((from.y - gy) / rh).floor() as i32;
                    let (lo, hi) = (k.min(key).clamp(0, 127) as u8, k.max(key).clamp(0, 127) as u8);
                    let raw = ((from.x - gx) / ppt).max(0.0);
                    if let Some(v) = self.p.parts[self.part].notes.get_mut(&id) {
                        // Нота короче сетки режется ровно там, где щёлкнули.
                        if edit::slice(v, snap(raw) as u32, lo, hi) || edit::slice(v, raw as u32, lo, hi) {
                            self.roll.selected.clear();
                        }
                    }
                }
                Drag::Move { orig, copy, .. } => self.settle(id, &orig, copy, false),
                Drag::Size { orig, .. } | Drag::Trim { orig, .. } | Drag::Stretch { orig, .. } => self.settle(id, &orig, false, true),
                Drag::Paint { .. } => {
                    let need = self.p.parts[self.part].notes.get(&id).into_iter().flatten().map(|n| n.t + 1).max();
                    self.grow(need.unwrap_or(0));
                }
                _ => {}
            }
        }
        // Тянут за край окна: поле едет следом.
        if matches!(self.roll.drag, Drag::Move { .. } | Drag::Size { .. } | Drag::Trim { .. } | Drag::Stretch { .. } | Drag::Frame(..) | Drag::End(_) | Drag::Paint { .. }) {
            let push = if m.x > field.right() - 14.0 { 9.0 } else if m.x < field.left() + 6.0 && self.roll.off > 0.0 { -9.0 } else { 0.0 };
            if push != 0.0 && ptr.delta().x * push >= 0.0 {
                self.roll.scroll = Some(self.roll.off + push);
                ui.ctx().request_repaint();
            }
        }
        if let (Some(k), false) = (sound, self.playing()) {
            self.preview(self.sel, k, 0.8);
        }
        if hot {
            let z = ui.input(|i| i.zoom_delta());
            if z != 1.0 && mods.shift {
                self.roll.rows = (self.roll.rows * z).clamp(0.6, 2.2);
            } else if z != 1.0 {
                self.zoom_roll(ppt * z, m.x - field.left());
            }
        }

        // Музыка ушла за край: поле плавно едет за ней.
        let playing = self.playing();
        if !playing {
            (self.roll.hands, self.roll.glide, self.roll.heard) = (false, None, false);
        } else if r.is_pointer_button_down_on() {
            (self.roll.hands, self.roll.glide) = (true, None);
        }
        if ui.input(|i| i.smooth_scroll_delta()) != Vec2::ZERO {
            self.roll.glide = None;
        }
        if let Some(x) = self.local_pos().filter(|_| playing && !self.roll.hands).map(|t| x_of(t as f32)) {
            let inside = x >= field.left() && x <= field.right();
            if !inside && self.roll.heard && self.roll.glide.is_none() {
                let most = (rect.width() - view.width()).max(0.0);
                self.roll.glide = Some((self.roll.off + x - field.left() - field.width() * 0.08).clamp(0.0, most));
            }
            self.roll.heard = inside || self.roll.glide.is_some();
        }
        if let Some(to) = self.roll.glide {
            let next = to + (self.roll.off - to) * (-12.0 * ui.input(|i| i.stable_dt).min(0.05)).exp();
            let near = !lively() || (next - to).abs() < 1.0;
            self.roll.scroll = Some(if near { to } else { next });
            if near {
                self.roll.glide = None;
            }
        }

        // ---------- Ноты ----------
        let empty = vec![];
        let notes = self.p.parts[self.part].notes.get(&id).unwrap_or(&empty);
        let pos = self.local_pos();
        let frame = if let Drag::Frame(from, _) = self.roll.drag { Some(Rect::from_two_pos(rect.min + from, m)) } else { None };
        let roles = crate::slide::roles(notes, ticks);
        // Поздние ноты поверх ранних, у каждой тёмная кромка: видно, где кончается одна и начинается другая.
        let mut order: Vec<usize> = (0..notes.len()).collect();
        order.sort_by_key(|i| notes[*i].t);
        for (i, n) in order.into_iter().map(|i| (i, &notes[i])) {
            let b = Rect::from_min_size(pos2(x_of(n.t as f32) + 0.5, y_of(n.key as i32)), vec2((n.len as f32 * ppt - 1.0).max(3.0), rh - 1.0));
            if !b.intersects(field) {
                continue;
            }
            let lit = playing && pos.is_some_and(|x| x >= n.t as f64 && x < (n.t + n.len) as f64);
            let mut c = if n.mute { mix(th.well, color, 0.3) } else { mix(th.key, color, 0.55 + 0.45 * n.vel) };
            // Слайд не ударяет сам, поэтому он бледнее. Ход высоты нарисован чертой поверх.
            let ride = matches!(roles.get(i), Some(crate::slide::Role::Rider { .. }));
            if ride {
                c = mix(th.well, color, 0.4);
            }
            if lit && !n.mute {
                c = mix(c, Color32::WHITE, 0.35);
            }
            pf.rect_filled(b, 2, c);
            // Рамка сразу показывает, какие ноты в неё попали.
            if self.roll.selected.contains(&i) || frame.is_some_and(|f| f.intersects(b)) {
                pf.rect_stroke(b, 2, Stroke::new(1.5, th.text), StrokeKind::Inside);
            } else if b.width() > 5.0 {
                pf.rect_stroke(b, 2, Stroke::new(1.0, mix(c, Color32::BLACK, 0.45)), StrokeKind::Inside);
            }
            if b.width() > 34.0 && !ride {
                pf.text(b.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, tr(NOTE_NAMES[n.key as usize % 12]), font(11.5), on(color));
            }
        }
        for (i, role) in roles.iter().enumerate() {
            let crate::slide::Role::Host { turns, n, end } = role else { continue };
            // Черта идёт там, где звук: по своей ноте, по слайду и дальше до самого конца.
            let at = |t: u32, k: u8| pos2(x_of(t as f32), y_of(k as i32) + rh * 0.5);
            let mut path = vec![at(turns[0].t.min(notes[i].t + notes[i].len), notes[i].key)];
            let mut key = notes[i].key as f32;
            for (q, t) in turns[..*n].iter().enumerate() {
                let next = turns[..*n].get(q + 1).map_or(*end, |x| x.t);
                let stop = (t.t + t.dur).min(next);
                path.push(pos2(x_of(t.t as f32), gy + (HIGH as f32 - key + 0.5) * rh));
                key += (t.to as f32 - key) * ((stop - t.t) as f32 / t.dur.max(1) as f32).min(1.0);
                path.push(pos2(x_of(stop as f32), gy + (HIGH as f32 - key + 0.5) * rh));
                // У медленного слайда ровного хвоста нет: шаг назад на пару точек дал бы клин.
                if x_of(next as f32) - 2.0 > x_of(stop as f32) + 1.0 {
                    path.push(pos2(x_of(next as f32) - 2.0, gy + (HIGH as f32 - key + 0.5) * rh));
                }
            }
            pf.add(Shape::line(path.clone(), Stroke::new(4.0, th.well)));
            pf.add(Shape::line(path, Stroke::new(2.0, th.text)));
        }
        if notes.is_empty() {
            let g = pf.layout_no_wrap(tr("Click to place a note, then drag its edge to make it longer").into(), font(14.0), th.dim);
            let b = Rect::from_center_size(field.center(), g.size() + vec2(32.0, 20.0));
            pf.rect(b, 6, th.card, Stroke::new(1.0, th.line), StrokeKind::Inside);
            pf.galley(b.min + vec2(16.0, 10.0), g, th.dim);
        }
        if let Some(f) = frame {
            pf.rect(f, 0, alpha(th.text, 0.08), Stroke::new(1.0, th.text), StrokeKind::Inside);
        }
        // Кнопка нажата, но не отпущена: видно, куда встанет нота.
        if matches!(self.roll.drag, Drag::Wait(_, false)) && hand == Hand::Draw && (!self.roll.framed || self.roll.selected.is_empty()) {
            let at = pos2(x_of((tick as u32 / g * g) as f32) + 0.5, y_of(near));
            pf.rect_filled(Rect::from_min_size(at, vec2((self.roll.len.max(g) as f32 * ppt - 1.0).max(3.0), rh - 1.0)), 2, alpha(color, 0.45));
        }
        let cut = match self.roll.drag {
            Drag::Cut(from) => Some((from.x, from.y, m.y)),
            // Нож показывает место разреза ещё до щелчка.
            _ if hand == Hand::Slice && hot && field.contains(m) && hit(notes).is_some() => Some((m.x, m.y, m.y)),
            _ => None,
        };
        if let Some((x, a, z)) = cut {
            let x = x_of(snap((x - gx) / ppt) as f32);
            pf.vline(x, Rangef::new(a.min(z) - rh * 0.6, a.max(z) + rh * 0.6), Stroke::new(2.0, th.text));
        }

        // Сила нот.
        let vr = Rect::from_min_max(pos2(view.left(), view.bottom() - vh), view.max);
        p.rect_filled(vr, 0, th.panel);
        p.hline(vr.x_range(), vr.top(), Stroke::new(1.0, th.line));
        let pv = p.with_clip_rect(Rect::from_min_max(pos2(field.left(), vr.top()), vr.max));
        for (i, n) in notes.iter().enumerate() {
            let x = x_of(n.t as f32) + 4.0;
            let y = |f: f32| vr.bottom() - 6.0 - f * (vh - 16.0);
            let at = y(beats::lane_get(n, lane));
            let c = if self.roll.selected.contains(&i) { th.text } else { color };
            pv.line_segment([pos2(x, y(beats::lane_zero(lane))), pos2(x, at)], Stroke::new(1.5, mix(th.panel, c, 0.7)));
            pv.rect_filled(Rect::from_center_size(pos2(x, at), vec2(8.0, 4.0)), 1, c);
        }
        if self.set.advanced {
            // Три строки вместо подписи: что показывает полоса.
            for (k, (name, tip)) in beats::LANES.iter().take(3).enumerate() {
                let b = Rect::from_min_size(vr.min + vec2(0.0, 2.0 + k as f32 * 18.0), vec2(KEYW - 4.0, 18.0));
                let q = ui.interact(b, ui.scope_id().with(("rlane", k)), Sense::click());
                if k == lane {
                    p.rect_filled(b.shrink2(vec2(0.0, 1.0)), 3, th.key);
                }
                p.text(b.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, fit(&p, tr(name), font(11.0), KEYW - 14.0), font(11.0), if k == lane { th.text } else { th.mute });
                hint(&q, tip);
                if q.clicked() {
                    self.pro.lane = k;
                }
            }
        } else {
            let name = fit(&p, tr("Velocity"), font(12.0), KEYW - 12.0);
            p.text(vr.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, name, font(12.0), th.mute);
        }

        // Линейка тактов.
        let rr = Rect::from_min_max(view.min, pos2(view.right(), view.top() + RULER));
        p.rect_filled(rr, 0, th.panel);
        let every = [1, 4, 8, 16].into_iter().find(|k| (k * bar) as f32 * ppt > 26.0).unwrap_or(32);
        for q in first / unit..last.div_ceil(unit) {
            let x = x_of((q * unit) as f32);
            let (n, k) = (q / meter.count, q % meter.count);
            let whole = k == 0 && n % every == 0;
            // Между тактами подписаны доли, а если просторно, то каждый счёт.
            let step = if k % meter.group == 0 { beat } else { unit };
            if x >= field.left() - 1.0 && (whole || k != 0 && step as f32 * ppt > 34.0) {
                let past = q * unit >= ticks;
                let (t, c) = if whole { (format!("{}", n + 1), if past { th.mute } else { th.text }) } else { (format!("{}.{}", n + 1, k + 1), if past { th.line } else { th.mute }) };
                p.text(pos2(x + 4.0, rr.center().y), Align2::LEFT_CENTER, t, font(11.0), c);
            }
        }
        let pr = p.with_clip_rect(Rect::from_min_max(pos2(field.left(), rr.top()), rr.max));
        // Ручка конца паттерна.
        let knob = Rect::from_center_size(pos2(stop, rr.center().y), vec2(8.0, 16.0));
        let held = on_stop || matches!(self.roll.drag, Drag::End(_));
        pr.rect(knob, 2, if held { th.text } else { mix(th.key, th.text, 0.45) }, Stroke::new(1.0, th.panel), StrokeKind::Outside);
        mark(ui.ctx(), "pattern end", knob);
        if let Some((lo, hi)) = brace(notes, &self.roll.selected) {
            let (a, z) = (x_of(lo as f32), x_of(hi as f32));
            let y = rr.bottom() - 4.0;
            pr.hline(Rangef::new(a, z), y, Stroke::new(2.0, th.text));
            let grip = Rect::from_center_size(pos2(z, y), vec2(8.0, 8.0));
            pr.rect(grip, 1, th.text, Stroke::new(1.0, th.panel), StrokeKind::Outside);
            mark(ui.ctx(), "stretch", grip);
        }
        if let Drag::End(bars) = self.roll.drag {
            let text = t!("Bars: {}", bars);
            let g = p.layout_no_wrap(text, font(13.0), th.text);
            let b = Rect::from_min_size(pos2((stop + 10.0).min(field.right() - g.size().x - 24.0), field.top() + 28.0), g.size() + vec2(16.0, 10.0));
            pf.rect(b, 4, th.card, Stroke::new(1.0, th.line), StrokeKind::Inside);
            pf.galley(b.min + vec2(8.0, 5.0), g, th.text);
        }
        if let Some(x) = pos {
            let x = x_of(x as f32);
            if x >= field.left() {
                p.vline(x, Rangef::new(rr.top(), view.bottom()), Stroke::new(1.5, th.lamp));
            }
        }

        // Клавиши.
        let kr = Rect::from_min_max(pos2(view.left(), field.top()), pos2(field.left(), field.bottom()));
        let pk = p.with_clip_rect(kr);
        pk.rect_filled(kr, 0, th.panel);
        let held = self.held();
        for k in LOW..=HIGH {
            let row = Rect::from_min_size(pos2(kr.left(), y_of(k as i32)), vec2(KEYW - 2.0, rh - 1.0));
            if !row.intersects(kr) {
                continue;
            }
            let black = matches!(k % 12, 1 | 3 | 6 | 8 | 10);
            let mut c = if black { Color32::from_rgb(28, 28, 30) } else { Color32::from_rgb(230, 227, 219) };
            let down = held.contains(&k) || matches!(self.roll.drag, Drag::Keys(_, d) if d == k);
            if down {
                c = color;
            }
            let w = if black { KEYW * 0.68 } else { KEYW - 2.0 };
            pk.rect_filled(Rect::from_min_size(row.min, vec2(w, rh - 1.0)), CornerRadius { ne: 2, se: 2, nw: 0, sw: 0 }, c);
            if k % 12 == 0 || k % 12 == self.p.root || (self.roll.in_scale && self.p.in_scale(k)) {
                let t = if k % 12 == 0 { key_name(k) } else { tr(NOTE_NAMES[k as usize % 12]).into() };
                pk.text(row.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, t, font(11.0), on(c));
            }
        }
        p.rect_filled(Rect::from_min_max(view.min, pos2(field.left(), field.top())), 0, th.panel);
        let tip = match self.roll.stamp {
            _ if hand != Hand::Draw => HANDS.iter().find(|x| x.0 == hand).map_or("", |x| x.2),
            _ if on_stop => "Drag to make the pattern longer or shorter",
            _ if on_brace => "Drag to stretch or squeeze the selected notes",
            1 => "Left button: click adds a note, drag paints many. Right button: drag selects, click deletes",
            _ => "Left button: click adds a chord, drag paints many. Right button: drag selects, click deletes",
        };
        hint(&r, tip);
        if let Some(b) = strip {
            if let Some(k) = action_bar(ui, &th, b, &names, &tips) {
                self.roll_edit(AT_HAND[k]);
            }
        }
        self.roll_menu(ui);
    }

    /// Меню правой кнопки: правка выделенного и вставка в указанное место.
    fn roll_menu(&mut self, ui: &mut Ui) {
        let Some((at, t)) = self.roll.menu else { return };
        let mut open = true;
        Popup::new(ui.scope_id().with("roll-menu"), ui.ctx().clone(), at, ui.layer_id()).kind(PopupKind::Menu).open_bool(&mut open).show(|ui| {
            ui.set_width(230.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            if !self.roll.clip.is_empty() && item(ui, "Paste here") {
                self.roll.at = Some(t);
                self.roll_edit(Edit::Paste);
                ui.close();
            }
            if item_key(ui, "Select all", "Ctrl+A") {
                self.nudge(Key::A, Modifiers::COMMAND);
                ui.close();
            }
            if !self.roll.selected.is_empty() {
                ui.separator();
                for (e, name, keys, _) in EDITS {
                    if item_key(ui, name, keys) {
                        self.roll_edit(e);
                        ui.close();
                    }
                }
            }
        });
        if !open {
            self.roll.menu = None;
        }
    }

    /// Мышь отпустили: наложения одинаковых нот убираются, паттерн подрастает, если нужно.
    fn settle(&mut self, id: u32, orig: &[(usize, Note)], copy: bool, tails: bool) {
        let Some(v) = self.p.parts[self.part].notes.get_mut(&id) else { return };
        let mine: Vec<usize> = orig.iter().map(|o| o.0).filter(|i| *i < v.len()).collect();
        // Место нужно под начало каждой ноты, а под хвост только если его сейчас вытянули.
        let need = orig.iter().filter_map(|(i, o)| {
            let n = v.get(*i)?;
            Some(if tails && n.t + n.len > o.t + o.len { n.t + n.len } else { n.t + 1 })
        });
        let need = need.max().unwrap_or(0);
        // Простой щелчок по ноте ничего не меняет.
        if copy || orig.iter().any(|(i, o)| v.get(*i).is_some_and(|n| n != o)) {
            let now = edit::untangle(v, &mine);
            self.roll.selected = now.into_iter().collect();
        }
        self.grow(need);
    }

    #[allow(clippy::too_many_arguments)]
    fn press(&mut self, id: u32, notes: &[Note], i: usize, tick: f32, key: i32, m: Modifiers, side: impl Fn(&Note) -> i32) {
        let orig = |s: &BTreeSet<usize>, v: &[Note]| s.iter().filter_map(|i| v.get(*i).map(|n| (*i, *n))).collect::<Vec<_>>();
        if m.shift {
            if !self.roll.selected.remove(&i) {
                self.roll.selected.insert(i);
            }
            self.roll.framed = !self.roll.selected.is_empty();
            return;
        }
        if !self.roll.selected.contains(&i) {
            self.roll.selected = BTreeSet::from([i]);
            self.roll.framed = false;
        }
        self.roll.len = notes[i].len;
        match side(&notes[i]) {
            1 => {
                self.roll.drag = Drag::Size { tick, orig: orig(&self.roll.selected, notes) };
                return;
            }
            -1 => {
                self.roll.drag = Drag::Trim { tick, orig: orig(&self.roll.selected, notes) };
                return;
            }
            _ => {}
        }
        if m.command {
            // Ctrl и перетаскивание: тянем копию, оригинал остаётся.
            if let Some(v) = self.p.parts[self.part].notes.get_mut(&id) {
                let copy: Vec<Note> = self.roll.selected.iter().filter_map(|i| notes.get(*i).copied()).collect();
                let from = v.len();
                v.extend(copy);
                self.roll.selected = (from..v.len()).collect();
            }
        }
        let now = self.p.parts[self.part].notes.get(&id).cloned().unwrap_or_default();
        self.roll.drag = Drag::Move { tick, key, orig: orig(&self.roll.selected, &now), last: 0, copy: m.command };
        if !self.playing() {
            self.preview(self.sel, notes[i].key, notes[i].vel);
        }
    }

    /// Один шаг рисования. В столбце остаётся одна нота мазка: повели выше или ниже, и она едет следом.
    fn brush(&mut self, id: u32, put: &mut Smear, t: u32, key: i32) -> Option<u8> {
        let (g, longest) = (self.roll.grid, self.longest());
        if t >= longest || !(LOW as i32..=HIGH as i32).contains(&key) {
            return None;
        }
        let root = if self.roll.in_scale { self.p.snap_key(key as u8) } else { key as u8 };
        if put.get(&t).is_some_and(|(k, _)| *k == root) {
            return None;
        }
        let new = if self.roll.stamp > 1 { styles::chord_from(&self.p, root, self.roll.stamp) } else { vec![root] };
        let (old, len) = (put.remove(&t).map_or_else(Vec::new, |(_, keys)| keys), g.min(longest - t));
        let v = self.p.parts[self.part].notes.entry(id).or_default();
        v.retain(|n| !(n.t == t && n.len == len && old.contains(&n.key)));
        let mut mine = Vec::new();
        for key in new {
            // Чужие ноты мазок не трогает и поверх них не пишет.
            if !v.iter().any(|n| n.key == key && n.t <= t && n.t + n.len > t) {
                v.push(Note { t, len, key, vel: 0.8, ..Note::default() });
                mine.push(key);
            }
        }
        if mine.is_empty() {
            return None;
        }
        put.insert(t, (root, mine));
        Some(root)
    }

    /// Щелчок по пустому месту: новая нота или аккорд.
    fn place(&mut self, id: u32, tick: f32, key: i32) {
        let (g, longest) = (self.roll.grid, self.longest());
        let ticks = self.p.parts[self.part].ticks(self.p.bar());
        let t = tick as u32 / g * g;
        if t >= longest || !(LOW as i32..=HIGH as i32).contains(&key) {
            return;
        }
        let end = if t < ticks { ticks } else { longest };
        let root = if self.roll.in_scale { self.p.snap_key(key as u8) } else { key as u8 };
        let keys = if self.roll.stamp > 1 { styles::chord_from(&self.p, root, self.roll.stamp) } else { vec![root] };
        let len = self.roll.len.max(g).min(end - t);
        let v = self.p.parts[self.part].notes.entry(id).or_default();
        let from = v.len();
        let fresh: Vec<Note> = keys.iter().map(|k| Note { t, len, key: *k, vel: 0.8, ..Note::default() }).collect();
        v.extend(fresh);
        // Новая нота сразу укорачивается до следующей такой же, чтобы они не слиплись.
        let mine: Vec<usize> = (from..v.len()).collect();
        let mine = edit::untangle(v, &mine);
        let from = mine.first().copied().unwrap_or(0);
        self.roll.selected = (from..v.len()).collect();
        self.roll.framed = false;
        self.grow(t + 1);
        if !self.playing() {
            for k in keys {
                self.preview(self.sel, k, 0.8);
            }
        }
    }
}
