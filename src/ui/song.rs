//! Вкладка «Arrange»: сборка песни из частей и линии автоматизации.
use super::beats::{HEAD, mini_notes};
use super::clips::{Ruler, Side};
use super::harmony::{self, Harmony};
use super::notes::{Edit, bar_names};
use super::zone::Pull;
use super::*;
use crate::tape::{self, Cut, Peaks};

pub const RULER: f32 = 26.0;
/// Высота всего, что стоит над паттернами: линейка и аккорды.
const TOP: f32 = RULER + harmony::LANE;
pub const ROW: f32 = 50.0;
const LANE: f32 = 72.0;

#[derive(Default, Clone, Copy)]
enum Drag {
    #[default]
    None,
    /// Нажали на пустое место: щелчок поставит блок, а протяжка начнёт рамку.
    Wait(Vec2, bool),
    Frame(Vec2, bool),
    /// Едут все выделенные блоки и звуки: тик, за который взялись, и начало звука под мышью.
    Move(f32, Option<u32>),
    Size { row: usize, clip: usize },
    /// Тянут край звука: за что взялись и где.
    Edge(Side, f32),
    Point { lane: usize, at: usize },
    Seek,
    /// Тянут по линейке: новый кусок для повтора или край прежнего.
    Rule(Pull),
    /// Правая кнопка: щелчок откроет меню, а протяжка сотрёт блоки по пути.
    Right(Vec2),
    Erase,
}

/// На чём открыли меню: блок паттерна или звук дорожки.
#[derive(Clone, Copy)]
pub enum On {
    Block(usize),
    Cut(usize, u32),
    Ruler,
}

#[derive(Clone, Copy)]
pub struct Menu {
    pub at: Pos2,
    pub on: Option<On>,
    pub tick: u32,
}

pub struct SongUi {
    ppb: f32,
    drag: Drag,
    /// Выделенные блоки: паттерн и такт начала.
    pub sel: Vec<(u32, u32)>,
    /// Выделенные звуки: дорожка и номер куска.
    pub cuts: Vec<(u32, u32)>,
    /// Блоки обвели рамкой: щелчок мимо снимет выделение, а не поставит новый.
    pub framed: bool,
    /// Мышь режет блоки и звуки.
    pub knife: bool,
    /// Скопированные блоки и звуки.
    buf: Vec<(u32, Clip)>,
    cuts_buf: Vec<(u32, Cut)>,
    /// Вставленное могло уйти за край: один раз прокручиваем к нему.
    pub show: bool,
    pub menu: Option<Menu>,
    pub harmony: Harmony,
    /// Дорожка, под которой раскрыты дубли, место, с которого ведут по дублю, и дубль под меню.
    pub unfold: Option<u32>,
    pub brush: Option<Pos2>,
    pub under: Option<usize>,
    /// Только что записали дубль: один раз прокручиваем к нему.
    pub reveal: bool,
    /// Блок, который только что поставили: паттерн, такт и когда.
    born: Option<(u32, u32, Instant)>,
    /// Куда вставить в следующий раз, если место указали мышью. В тиках.
    at: Option<u32>,
    /// Куда прокрутить линейку и что сейчас видно: сдвиг и ширина.
    scroll: Option<f32>,
    view: (f32, f32),
    /// Волны открытых записей: по имени файла, с приметой самой записи.
    /// Прямоугольник, который должен оказаться на экране и по высоте тоже.
    pub rise: Option<Rect>,
    pub peaks: HashMap<String, ((usize, usize), Arc<Peaks>)>,
    /// Звуки до жеста: все, без едущих и сами едущие. Номер следующего объекта до и после копирования.
    pub cuts_was: Vec<Vec<Cut>>,
    pub cuts_base: Vec<Vec<Cut>>,
    pub cuts_orig: Vec<(usize, Cut)>,
    cuts_sel: Vec<(u32, u32)>,
    pub ids: [u32; 2],
    /// Точка линии темпа, для которой сейчас набирают число: дорожка, номер точки и текст.
    typing: Option<(usize, usize, String)>,
    /// Что было до перетаскивания: все дорожки, они же без едущих блоков и сами едущие блоки.
    was: Vec<Vec<Clip>>,
    base: Vec<Vec<Clip>>,
    orig: Vec<(usize, Clip)>,
}

/// Действия на полоске у выделенных блоков.
const AT_HAND: [Edit; 5] = [Edit::Copy, Edit::Cut, Edit::Paste, Edit::Double, Edit::Delete];

impl Default for SongUi {
    fn default() -> Self {
        Self {
            ppb: 26.0,
            drag: Drag::None,
            sel: vec![],
            cuts: vec![],
            framed: false,
            knife: false,
            buf: vec![],
            cuts_buf: vec![],
            show: false,
            menu: None,
            harmony: Harmony::default(),
            unfold: None,
            brush: None,
            under: None,
            reveal: false,
            born: None,
            at: None,
            scroll: None,
            view: (0.0, 0.0),
            rise: None,
            peaks: HashMap::new(),
            cuts_was: vec![],
            cuts_base: vec![],
            cuts_orig: vec![],
            cuts_sel: vec![],
            ids: [0; 2],
            typing: None,
            was: vec![],
            base: vec![],
            orig: vec![],
        }
    }
}

impl SongUi {
    /// Выделено ли хоть что-нибудь.
    pub fn any(&self) -> bool {
        !self.sel.is_empty() || !self.cuts.is_empty()
    }

    pub fn clear(&mut self) {
        self.sel.clear();
        self.cuts.clear();
        self.framed = false;
    }

    /// Снимает выделение, закрывает меню и убирает нож.
    pub fn forget(&mut self) {
        self.clear();
        self.menu = None;
        self.harmony = Harmony::default();
        self.brush = None;
        self.typing = None;
        self.drag = Drag::None;
        self.knife = false;
    }

    /// Меняет масштаб так, чтобы место `keep` на экране не сдвинулось.
    fn rescale(&mut self, ppb: f32, keep: f32) {
        let bar = (self.view.0 + keep) / self.ppb;
        self.ppb = ppb.clamp(3.0, 640.0);
        self.scroll = Some((bar * self.ppb - keep).max(0.0));
    }
}

/// Самая мелкая сетка, у которой между линиями хотя бы `room` точек: шестнадцатая, доля или такт.
pub fn grid(ppb: f32, m: &Meter, room: f32) -> u32 {
    [STEP, m.unit, m.bar()].into_iter().find(|t| *t as f32 / m.bar() as f32 * ppb >= room).unwrap_or(m.bar())
}

/// Действия на полоске у выделенного звука.
const SOUND_BAR: ([&str; 5], [&str; 5]) = (
    ["Volume and speed", "Split", "Duplicate", "Copy", "Delete"],
    [
        "Volume, pitch, speed and smooth edges. Right click on the sound opens the same",
        "Cuts the sound at the playhead. If the playhead is elsewhere, gives you the knife",
        "Repeats the sound right after itself. Ctrl+D",
        "Copies the selected sounds. Ctrl+C",
        "Deletes the selected sounds. Del",
    ],
);

impl App {
    pub fn song_tab(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.horizontal_wrapped(|ui| {
            let r = btn(ui, &th, "Auto arrange", Look::Key);
            hint(&r, "Lays your patterns out as a song: intro, verse, hook, ending");
            if r.clicked() {
                styles::arrange(&mut self.p);
                if self.p.song_bars() == 0 {
                    self.note(tr("Make a beat or a melody in at least one pattern first"), true);
                }
            }
            let r = btn(ui, &th, "New pattern", Look::Key);
            hint(&r, "Adds one more pattern: a hook, a bridge or an ending");
            if r.clicked() {
                self.acts.push(Act::AddPart);
            }
            let r = btn(ui, &th, "Add sound", Look::Key);
            hint(&r, "Puts a sound file into the track at the playhead: a loop, a voice or a whole song. You can also drop a file onto the window");
            if r.clicked() {
                self.pick_wav(None);
            }
            if icon_btn(ui, &th, Icon::Knife, CTL, self.song.knife, "Knife: click a sound or a block to cut it there. K").clicked() {
                self.song.knife = !self.song.knife;
            }
            let r = btn(ui, &th, "Automate", Look::Menu);
            hint(&r, "Makes a volume or any other control move by itself during the track");
            Popup::menu(&r).show(|ui| {
                ui.set_width(330.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                if item(ui, "Tempo line") {
                    self.acts.push(Act::Automate(Target::Tempo));
                    ui.close();
                }
                if item(ui, "Slow down the ending") {
                    self.slow_ending();
                    ui.close();
                }
                ui.separator();
                if item(ui, "Master volume") {
                    self.acts.push(Act::Automate(Target::MasterVol));
                    ui.close();
                }
                for t in &self.p.tracks {
                    if item(ui, &t!("Volume: {}", tr(&t.name))) {
                        self.acts.push(Act::Automate(Target::TrackVol(t.id)));
                        ui.close();
                    }
                }
                let moved = self.plug_moved();
                if !moved.is_empty() {
                    ui.separator();
                    menu_head(ui, &th, "Plugin controls you moved last");
                    for t in moved {
                        let name = self.target_name(t).0;
                        let short = fit(ui.painter(), &name, font(14.0), 300.0);
                        if item_raw(ui, &short, "", &name) {
                            self.acts.push(Act::Automate(t));
                            ui.close();
                        }
                    }
                }
                ui.separator();
                menu_head(ui, &th, "For any other control, right-click it");
            });
            if let Some(z) = self.p.zone {
                let r = btn(ui, &th, "Loop the piece", Look::Lamp(z.on));
                hint(&r, "Repeats the piece marked on the ruler. Right click on the ruler removes it");
                if r.clicked() {
                    self.flip_zone();
                }
            } else {
                let r = btn(ui, &th, "Loop song", Look::Lamp(self.loop_song));
                hint(&r, "Starts the track again when it ends. To repeat only a piece, drag along the ruler");
                if r.clicked() {
                    self.loop_song = !self.loop_song;
                    self.send(Cmd::LoopSong(self.loop_song));
                }
            }
            let on_ = self.mic.is_some();
            let r = btn(ui, &th, if on_ { "Stop recording" } else { "Record voice" }, if on_ { Look::Lamp(true) } else { Look::Key });
            hint(&r, "Records the microphone over the music. Wear headphones so the music stays out of the recording");
            if r.clicked() {
                self.toggle_voice(None);
            }
            if let Some(rec) = &self.mic {
                let (lv, sec) = (rec.mic.level(), rec.mic.seconds());
                super::mic::level(ui, &th, lv, 120.0);
                label(ui, &format!("{}:{:02}", sec as u32 / 60, sec as u32 % 60), 13.0, th.text);
            } else {
                let r = icon_btn(ui, &th, Icon::Set, CTL, false, "Microphone, count before recording and matching the voice to the music");
                Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.mic_menu(ui));
            }
            let r = btn(ui, &th, "Tools", Look::Menu);
            hint(&r, "Works at the playhead: insert or remove bars, split a block, make a unique copy, double the track");
            Popup::menu(&r).show(|ui| self.song_menu(ui));
            // В узком окне остаётся короткий ползунок без подписи.
            let room = ui.available_size_before_wrap().x;
            if room > 56.0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().slider_width = (room - 20.0).min(110.0);
                    let mut ppb = self.song.ppb;
                    let r = ui.add(Slider::new(&mut ppb, 3.0..=640.0).logarithmic(true).show_value(false));
                    hint(&r, "Zooms the timeline. Ctrl+wheel does the same");
                    if ppb != self.song.ppb {
                        self.song.rescale(ppb, self.song.view.1 / 2.0);
                    }
                    if room > 210.0 {
                        label(ui, "Zoom", 13.0, th.mute);
                    }
                });
            }
        });
        let bars = (self.p.song_bars() + 8).max(40);
        let (np, na) = (self.p.parts.len(), self.p.autos.len());
        let sounds = self.sound_rows();
        // Сетка тянется до низа окна, пустого места под дорожками нет.
        let open = self.unfolded(&sounds);
        let h = (TOP + (np + sounds.len()) as f32 * ROW + open.map_or(0.0, |o| o.1) + na as f32 * LANE + 8.0).max(ui.available_height() - 12.0);
        ScrollArea::vertical().id_salt("song").auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                ui.vertical(|ui| {
                    ui.set_width(self.song_head());
                    let (r, _) = ui.allocate_exact_size(vec2(self.song_head(), RULER), Sense::hover());
                    let sec = self.song_secs();
                    let t = t!("Track length {}", format!("{}:{:02}", sec as u32 / 60, sec as u32 % 60));
                    ui.painter().text(r.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, t, font(12.5), th.mute);
                    self.chord_head(ui);
                    for i in 0..np {
                        self.part_head(ui, i);
                    }
                    for (k, i) in sounds.iter().enumerate() {
                        self.sound_head(ui, *i);
                        if open.is_some_and(|o| o.0 == k) {
                            self.take_heads(ui, *i);
                        }
                    }
                    for i in 0..na {
                        self.lane_head(ui, i);
                    }
                });
                let w = (bars as f32 * self.song.ppb).max(ui.available_width());
                let mut area = ScrollArea::horizontal().id_salt("song-grid").auto_shrink([false, true]);
                if let Some(x) = self.song.scroll.take() {
                    area = area.horizontal_scroll_offset(x);
                }
                area.show(ui, |ui| {
                    let (rect, r) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
                    self.song.view = (ui.clip_rect().left() - rect.left(), ui.clip_rect().width());
                    self.timeline(ui, rect, r, &sounds);
                });
                if let Some(b) = self.song.rise.take() {
                    ui.scroll_to_rect(b.expand2(vec2(0.0, 8.0)), None);
                }
            });
        });
    }

    /// В Advanced имена паттернов уже: место нужнее самому плейлисту.
    pub fn song_head(&self) -> f32 {
        if self.set.advanced { 156.0 } else { HEAD }
    }

    fn song_menu(&mut self, ui: &mut Ui) {
        ui.set_width(250.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        let bar = (self.pos() / self.p.bar() as f64) as u32;
        let th = self.th();
        if self.p.song_bars() > 0 {
            if item(ui, "Double the whole track") {
                edit::double_song(&mut self.p);
                ui.close();
            }
            ui.separator();
        }
        menu_head(ui, &th, &t!("At bar {}", bar + 1));
        if item(ui, "Insert 4 bars") {
            edit::insert_bars(&mut self.p, bar, 4);
            ui.close();
        }
        if item(ui, "Remove 4 bars") {
            edit::remove_bars(&mut self.p, bar, 4);
            ui.close();
        }
        if item(ui, "Split all blocks") {
            for x in &mut self.p.parts {
                edit::split(&mut x.clips, bar);
            }
            let (clock, at) = (Clock::new(&self.p), bar * self.p.bar());
            for t in &mut self.p.tracks {
                tape::split(&mut t.cuts, at, &mut self.p.next_id, &clock);
            }
            ui.close();
        }
        if item(ui, "Make a unique copy") {
            // Блок под курсором получает собственный паттерн, остальные блоки не меняются.
            let i = self.part;
            match self.p.parts[i].clips.iter().position(|c| bar >= c.bar && bar < c.bar + c.len) {
                Some(k) => {
                    let c = self.p.parts[i].clips.remove(k);
                    let mut x = self.p.parts[i].clone();
                    x.id = self.p.new_id();
                    x.name = format!("{} 2", tr(&x.name));
                    x.color += 1;
                    x.clips = vec![c];
                    self.p.parts.insert(i + 1, x);
                    self.pick_part(i + 1);
                }
                None => self.note(tr("Move the playhead onto a block of the selected pattern first"), true),
            }
            ui.close();
        }
    }

    fn part_head(&mut self, ui: &mut Ui, i: usize) {
        let th = self.th();
        let (head, adv) = (self.song_head(), self.set.advanced);
        let (rect, _) = ui.allocate_exact_size(vec2(head, ROW), Sense::hover());
        let rect = rect.shrink2(vec2(0.0, 2.0));
        let r = ui.interact(rect, ui.scope_id().with(("ph", i)), Sense::click());
        let x = &self.p.parts[i];
        let p = ui.painter_at(rect);
        plaque(&p, &th, rect, col(x.color), self.part == i, r.hovered());
        let ink = if x.mute { th.mute } else { th.text };
        let room = head - if adv { 48.0 } else { 104.0 };
        let name = fit(&p, tr(&x.name), font(14.0), room);
        p.text(rect.left_top() + vec2(14.0, 15.0), Align2::LEFT_CENTER, name, font(14.0), ink);
        let about = t!("Bars: {}, blocks: {}", x.bars, x.clips.len());
        p.text(rect.left_top() + vec2(14.0, 33.0), Align2::LEFT_CENTER, fit(&p, &about, font(12.0), room), font(12.0), th.mute);
        let (mute, name) = (x.mute, tr(&x.name).to_string());
        hint(&r, "Click selects the pattern, right click shows actions");
        if r.clicked() {
            self.pick_part(i);
        }
        if r.double_clicked() {
            self.rename = Some((Named::Part(i), name));
        }
        r.context_menu(|ui| self.part_menu(ui, i));
        let b = |k: f32, w: f32| Rect::from_center_size(pos2(rect.right() - k, rect.center().y), vec2(w, 22.0));
        if mini(ui, &th, b(19.0, 22.0), ui.scope_id().with(("pm", i)), "M", mute.then_some(th.bad), "Mute: leaves this pattern out of the song") {
            self.p.parts[i].mute = !mute;
        }
        if adv {
            return;
        }
        // Кнопка подстраивается под слово: в немецком оно вдвое длиннее.
        let w = (p.layout_no_wrap(tr("Edit").into(), font(12.0), th.text).size().x + 16.0).clamp(48.0, 78.0);
        if mini(ui, &th, b(34.0 + w * 0.5, w), ui.scope_id().with(("po", i)), "Edit", None, "Opens this pattern in the beat editor") {
            self.pick_part(i);
            self.tab = Tab::Beats;
        }
    }

    fn lane_head(&mut self, ui: &mut Ui, i: usize) {
        let th = self.th();
        let (rect, _) = ui.allocate_exact_size(vec2(self.song_head(), LANE), Sense::hover());
        let rect = rect.shrink2(vec2(0.0, 2.0));
        let (name, c) = self.target_name(self.p.autos[i].target);
        let p = ui.painter_at(rect);
        plaque(&p, &th, rect, col(c), false, false);
        p.text(rect.left_top() + vec2(14.0, 18.0), Align2::LEFT_CENTER, fit(&p, &name, font(13.0), rect.width() - 28.0), font(13.0), th.text);
        let on_ = self.p.autos[i].on;
        let b = |k: f32, w: f32| Rect::from_min_size(pos2(rect.left() + 14.0 + k, rect.bottom() - 32.0), vec2(w, 22.0));
        if mini(ui, &th, b(0.0, 44.0), ui.scope_id().with(("ao", i)), if on_ { "On" } else { "Off" }, on_.then_some(mix(th.key, th.text, 0.22)), "Turns this automation on or off") {
            self.p.autos[i].on = !on_;
        }
        if mini(ui, &th, b(50.0, 70.0), ui.scope_id().with(("ad", i)), "Delete", None, "Deletes the automation, the control returns to its own value") {
            self.p.autos[i].pts.clear();
        }
    }

    /// Выделенные блоки, которые ещё на месте: номер паттерна и сам блок.
    pub fn chosen(&self) -> Vec<(usize, Clip)> {
        let find = |(id, bar): &(u32, u32)| {
            let i = self.p.parts.iter().position(|x| x.id == *id)?;
            Some((i, *self.p.parts[i].clips.iter().find(|c| c.bar == *bar)?))
        };
        self.song.sel.iter().filter_map(find).collect()
    }

    /// Запоминает, что едет и что стоит. С копией оригиналы остаются на местах.
    pub fn grab_blocks(&mut self, copy: bool) {
        self.song.orig = self.chosen();
        self.song.was = self.p.parts.iter().map(|x| x.clips.clone()).collect();
        self.song.base = self.song.was.clone();
        if !copy {
            for (i, c) in &self.song.orig {
                self.song.base[*i].retain(|x| x.bar != c.bar);
            }
        }
        self.song.cuts_sel.clone_from(&self.song.cuts);
        self.song.cuts_orig = self.chosen_cuts();
        self.song.cuts_was = self.p.tracks.iter().map(|t| t.cuts.clone()).collect();
        self.song.cuts_base = self.song.cuts_was.clone();
        self.song.ids = [self.p.next_id; 2];
        for (i, c) in &mut self.song.cuts_orig {
            if copy {
                self.song.ids[1] += 1;
                c.id = self.song.ids[1];
            } else {
                self.song.cuts_base[*i].retain(|x| x.id != c.id);
            }
        }
    }

    /// Ставит взятые блоки и звуки со сдвигом в тиках. Чужие под ними укорачиваются. Возвращает настоящий сдвиг.
    fn put_blocks(&mut self, d: i64) -> i64 {
        let long = self.p.bar() as i64;
        let low = self.song.orig.iter().map(|x| x.1.bar as i64 * long).chain(self.song.cuts_orig.iter().map(|x| x.1.t as i64)).min().unwrap_or(0);
        let mut d = d.max(-low);
        if !self.song.orig.is_empty() {
            // Блоки стоят только на тактах, звуки едут вместе с ними.
            d = d / long * long;
        }
        if d == 0 {
            for (t, v) in self.p.tracks.iter_mut().zip(&self.song.cuts_was) {
                t.cuts.clone_from(v);
            }
            self.p.next_id = self.song.ids[0];
            self.song.cuts.clone_from(&self.song.cuts_sel);
        } else {
            let list: Vec<(usize, Cut)> = self.song.cuts_orig.iter().map(|(i, c)| (*i, Cut { t: (c.t as i64 + d).min(2000 * long) as u32, ..*c })).collect();
            self.lay_cuts(&list);
        }
        let real = d;
        let d = (d / long) as i32;
        let from = if d == 0 { &self.song.was } else { &self.song.base };
        for (x, v) in self.p.parts.iter_mut().zip(from) {
            x.clips.clone_from(v);
        }
        self.song.sel.clear();
        for (i, c) in &self.song.orig {
            let bar = (c.bar as i32 + d).min(2000) as u32;
            let x = &mut self.p.parts[*i];
            if d != 0 {
                x.clips.push(Clip { bar, ..*c });
                let last = x.clips.len() - 1;
                tidy(&mut x.clips, last);
            }
            self.song.sel.push((x.id, bar));
        }
        real
    }

    /// Копирование, вставка и удаление блоков. Вставка ищет свободное место и ничего не затирает.
    pub fn song_edit(&mut self, e: Edit) {
        let here = self.song.at.take();
        let now = self.chosen();
        let own: Vec<(u32, Clip)> = now.iter().map(|(i, c)| (self.p.parts[*i].id, *c)).collect();
        let own_cuts: Vec<(u32, Cut)> = self.chosen_cuts().iter().map(|(i, c)| (self.p.tracks[*i].id, *c)).collect();
        let none = own.is_empty() && own_cuts.is_empty();
        if none && e != Edit::Paste {
            self.note(tr("Select the blocks first: hold the left button and drag a frame around them"), true);
            return;
        }
        if matches!(e, Edit::Copy | Edit::Cut) {
            self.song.buf.clone_from(&own);
            self.song.cuts_buf.clone_from(&own_cuts);
        }
        match e {
            Edit::Slide => {}
            Edit::Copy => self.note(t!("Blocks copied: {}", own.len() + own_cuts.len()), false),
            Edit::Cut | Edit::Delete => {
                for (i, c) in now {
                    self.p.parts[i].clips.retain(|x| x.bar != c.bar);
                }
                for (id, c) in own_cuts {
                    self.p.tracks.iter_mut().filter(|t| t.id == id).for_each(|t| t.cuts.retain(|x| x.id != c.id));
                }
                self.song.clear();
            }
            Edit::Paste | Edit::Double | Edit::Fill => {
                let (add, snd) = if e == Edit::Paste { (self.song.buf.clone(), self.song.cuts_buf.clone()) } else { (own.clone(), own_cuts.clone()) };
                let (after, after_snd) = if none { (&add, &snd) } else { (&own, &own_cuts) };
                let (long, clock) = (self.p.bar(), Clock::new(&self.p));
                // Конец звука почти на линии сетки считается стоящим на ней.
                let last = |c: &Cut| (c.end(&clock) - 0.5).ceil() as u32;
                let end = after.iter().map(|x| (x.1.bar + x.1.len) * long).chain(after_snd.iter().map(|x| last(&x.1))).max();
                let (Some(from), Some(end)) = (add.iter().map(|x| x.1.bar * long).chain(snd.iter().map(|x| x.1.t)).min(), end) else {
                    self.note(tr("Copy some blocks first"), true);
                    return;
                };
                // Блоки ложатся на такты, одни только звуки могут встать на любую долю.
                let only = add.is_empty();
                let unit = if only { self.p.meter().unit } else { long };
                let from = if only { from } else { from / long * long };
                let first = match here {
                    Some(t) => if only { t } else { t / long * long },
                    None => end.div_ceil(unit) * unit,
                };
                let free = |to: u32| {
                    let block = |(id, c): &(u32, Clip)| {
                        let a = c.bar - from / long + to / long;
                        self.p.parts.iter().filter(|x| x.id == *id).all(|x| x.clips.iter().all(|q| q.bar + q.len <= a || q.bar >= a + c.len))
                    };
                    let sound = |(id, c): &(u32, Cut)| {
                        let y = Cut { t: c.t - from + to, ..*c };
                        let z = y.end(&clock);
                        self.p.tracks.iter().filter(|t| t.id == *id).all(|t| t.cuts.iter().all(|q| q.end(&clock) <= y.t as f64 + 0.5 || q.t as f64 >= z - 0.5))
                    };
                    add.iter().all(block) && snd.iter().all(sound)
                };
                let Some(to) = (0..).map(|k| first + k * unit).take_while(|t| *t < 2000 * long).find(|t| free(*t)) else { return };
                self.song.clear();
                for (id, c) in add {
                    if let Some(x) = self.p.parts.iter_mut().find(|x| x.id == id) {
                        let bar = c.bar - from / long + to / long;
                        x.clips.push(Clip { bar, ..c });
                        x.clips.sort_by_key(|c| c.bar);
                        self.song.sel.push((id, bar));
                    }
                }
                for (id, c) in snd {
                    let new = self.p.new_id();
                    if let Some(t) = self.p.tracks.iter_mut().find(|t| t.id == id) {
                        t.cuts.push(Cut { id: new, t: c.t - from + to, ..c });
                        t.cuts.sort_by_key(|c| c.t);
                        self.song.cuts.push((id, new));
                    }
                }
                self.song.framed = true;
                self.song.show = true;
                self.note(t!("Placed at bar {}", to / long + 1), false);
            }
        }
    }

    pub fn song_key(&mut self, k: Key, m: Modifiers) {
        match k {
            Key::C if m.command => self.song_edit(Edit::Copy),
            Key::X if m.command => self.song_edit(Edit::Cut),
            Key::V if m.command => self.song_edit(Edit::Paste),
            Key::D | Key::B if m.command => self.song_edit(Edit::Double),
            Key::R if m.command => self.loop_chosen(),
            Key::A if m.command => {
                self.song.sel = self.p.parts.iter().flat_map(|x| x.clips.iter().map(|c| (x.id, c.bar))).collect();
                self.song.cuts = self.p.tracks.iter().flat_map(|t| t.cuts.iter().map(|c| (t.id, c.id))).collect();
                self.song.framed = true;
            }
            Key::Delete | Key::Backspace if self.song.any() => self.song_edit(Edit::Delete),
            Key::ArrowLeft | Key::ArrowRight if self.song.any() => {
                self.grab_blocks(false);
                let step = if self.song.sel.is_empty() { grid(self.song.ppb, self.p.meter(), 6.0) } else { self.p.bar() } as i64;
                let d = self.put_blocks(if k == Key::ArrowLeft { -step } else { step });
                self.drag_takes(d);
            }
            _ => {}
        }
    }

    fn timeline(&mut self, ui: &mut Ui, rect: Rect, r: Response, sounds: &[usize]) {
        let th = self.th();
        let p = ui.painter_at(rect.intersect(ui.clip_rect()));
        let ppb = self.song.ppb;
        let (long, unit, bpm) = (self.p.bar() as f32, self.p.meter().unit, self.p.bpm);
        let (np, ns, na) = (self.p.parts.len(), sounds.len(), self.p.autos.len());
        let clock = Clock::new(&self.p);
        let ruler = Ruler { left: rect.left(), px: ppb / long };
        let waves: Vec<Option<Arc<Peaks>>> = sounds.iter().map(|i| self.peaks(*i)).collect();
        // Номер линии темпа, если она есть.
        let paced = self.p.autos.iter().position(|a| a.target == Target::Tempo);
        let total = (rect.width() / ppb) as u32;
        let x_of = |bar: f32| rect.left() + bar * ppb;
        // Под раскрытой строкой со звуком лежат её дубли, всё остальное ниже.
        let open = self.unfolded(sounds);
        let row_y = |i: usize| rect.top() + TOP + i as f32 * ROW + open.filter(|o| i > np + o.0).map_or(0.0, |o| o.1);
        let take_box = open.map(|(k, h)| Rect::from_min_size(pos2(rect.left(), row_y(np + k) + ROW), vec2(rect.width(), h)));
        let lane_y = |i: usize| row_y(np + ns) + i as f32 * LANE;

        let field = Rect::from_min_max(pos2(rect.left(), rect.top() + TOP), rect.max);
        let lane_box = Rect::from_min_max(pos2(rect.left(), rect.top() + RULER), pos2(rect.right(), rect.top() + TOP));
        p.rect_filled(field, 0, th.well);
        for i in 0..np {
            let rr = Rect::from_min_size(pos2(rect.left(), row_y(i)), vec2(rect.width(), ROW));
            if self.part == i {
                p.rect_filled(rr, 0, mix(th.well, th.key, 0.4));
            }
            p.hline(rect.x_range(), rr.bottom(), Stroke::new(1.0, alpha(th.line, 0.7)));
        }
        for i in 0..ns {
            p.hline(rect.x_range(), row_y(np + i + 1), Stroke::new(1.0, alpha(th.line, 0.7)));
        }
        for i in 0..na {
            p.hline(rect.x_range(), lane_y(i + 1), Stroke::new(1.0, alpha(th.line, 0.7)));
        }
        // Вблизи видны доли, ещё ближе шестнадцатые.
        let small = grid(ppb, self.p.meter(), 14.0);
        if small < self.p.bar() {
            let seen = p.clip_rect();
            let step = small as f32 * ruler.px;
            let first = ((seen.left() - rect.left()) / step).max(0.0) as u32;
            for k in first..first + (seen.width() / step) as u32 + 2 {
                p.vline(ruler.x((k * small) as f64), Rangef::new(rect.top() + RULER, rect.bottom()), Stroke::new(1.0, alpha(th.line, if k * small % unit == 0 { 0.4 } else { 0.2 })));
            }
        }
        let every = if ppb > 30.0 { 1 } else if ppb > 14.0 { 4 } else if ppb > 5.0 { 8 } else { 16 };
        for b in 0..=total {
            let strong = b % 4 == 0;
            if ppb < 6.0 && !strong {
                continue;
            }
            let top = if b % every == 0 { rect.top() + RULER - 8.0 } else { rect.top() + RULER };
            p.vline(x_of(b as f32), Rangef::new(top, rect.bottom()), Stroke::new(1.0, if strong { mix(th.line, th.text, 0.12) } else { alpha(th.line, 0.45) }));
            if b % every == 0 {
                p.text(pos2(x_of(b as f32) + 4.0, rect.top() + RULER * 0.4), Align2::LEFT_CENTER, b + 1, font(11.5), if strong { th.dim } else { th.mute });
            }
        }
        if self.p.song_bars() == 0 {
            let at = pos2(ui.clip_rect().center().x, row_y(0) + ROW * 0.5);
            p.text(at, Align2::CENTER_CENTER, tr("Click a row to place its pattern, or press Auto arrange"), font(13.5), th.dim);
        }
        for (i, x) in self.p.parts.iter().enumerate() {
            let color = if x.mute { mix(th.well, col(x.color), 0.35) } else { col(x.color) };
            for c in &x.clips {
                let b = Rect::from_min_max(pos2(x_of(c.bar as f32) + 0.5, row_y(i) + 2.0), pos2(x_of((c.bar + c.len) as f32) - 0.5, row_y(i) + ROW - 2.0));
                if !b.intersects(p.clip_rect()) {
                    continue;
                }
                // Поставленный блок мягко ложится на место.
                let fresh = self.song.born.filter(|q| (q.0, q.1) == (x.id, c.bar) && lively()).map(|q| q.2.elapsed().as_secs_f32()).filter(|s| *s < 0.35);
                let b = fresh.map_or(b, |s| {
                    ui.ctx().request_repaint();
                    b.expand(3.0 * (-s * 13.0).exp() * (s * 26.0).cos())
                });
                // Полоска с именем и тёмное поле с нотами, как плёнка с подписью.
                p.rect_filled(b, 3, mix(th.well, color, 0.26));
                p.rect_filled(Rect::from_min_size(b.min, vec2(b.width(), 15.0)), CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, color);
                let w = x.bars as f32 * ppb;
                let pq = p.with_clip_rect(b.intersect(p.clip_rect()));
                for k in 0..(c.len + c.off).div_ceil(x.bars.max(1)) {
                    let q = Rect::from_min_size(pos2(b.left() + k as f32 * w - c.off as f32 * ppb, b.top() + 18.0), vec2(w - 1.0, b.height() - 21.0));
                    if q.right() < b.left() {
                        continue;
                    }
                    if q.left() > b.left() + 1.0 {
                        pq.vline(q.left(), Rangef::new(b.top() + 15.0, b.bottom()), Stroke::new(1.0, alpha(color, 0.4)));
                    }
                    self.clip_picture(&pq, q, x, mix(color, th.text, 0.25));
                }
                let name = fit(&p, tr(&x.name), font(11.5), b.width() - 10.0);
                p.text(b.left_top() + vec2(5.0, 7.5), Align2::LEFT_CENTER, name, font(11.5), on(color));
            }
        }
        for (i, a) in self.p.autos.iter().enumerate() {
            let lr = Rect::from_min_size(pos2(rect.left(), lane_y(i) + 2.0), vec2(rect.width(), LANE - 4.0));
            let c = if a.on { col(self.target_name(a.target).1) } else { th.mute };
            let at = |q: &(u32, f32)| pos2(x_of(q.0 as f32 / long), lr.bottom() - 6.0 - q.1 * (lr.height() - 12.0));
            let mut pts: Vec<Pos2> = a.pts.iter().map(at).collect();
            if let (Some(f), Some(l)) = (pts.first().copied(), pts.last().copied()) {
                pts.insert(0, pos2(rect.left(), f.y));
                pts.push(pos2(rect.right(), l.y));
                p.line(pts, Stroke::new(1.5, c));
            }
            for q in &a.pts {
                p.circle(at(q), 4.0, th.well, Stroke::new(1.5, c));
            }
            // У линии темпа подписано число ударов в минуту, если соседние подписи не налезают.
            let mut free = f32::NEG_INFINITY;
            for (k, q) in a.pts.iter().enumerate().filter(|_| paced == Some(i)) {
                let (o, up) = (at(q), q.1 < 0.7);
                // На ступеньке две точки в одном месте, важна вторая: с неё идёт новый темп.
                let step = a.pts.get(k + 1).is_some_and(|n| n.0 == q.0);
                if step || o.x < free || self.song.typing.as_ref().is_some_and(|t| t.1 == k) {
                    continue;
                }
                let text = format!("{:.0}", tempo::ratio(q.1) * bpm as f64);
                let b = p.text(o + vec2(7.0, if up { -9.0 } else { 9.0 }), Align2::LEFT_CENTER, text, font(11.5), if a.on { th.text } else { th.mute });
                free = b.right() + 4.0;
            }
        }
        for (k, i) in sounds.iter().enumerate() {
            let t = &self.p.tracks[*i];
            for c in &t.cuts {
                let b = ruler.frame(c, &clock, row_y(np + k));
                if b.intersects(p.clip_rect()) {
                    let hot = r.contains_pointer() && r.hover_pos().is_some_and(|m| b.contains(m)) || self.song.cuts.contains(&(t.id, c.id));
                    self.paint_cut(&p.with_clip_rect(b.expand(1.0).intersect(p.clip_rect())), &ruler, b, *i, c, waves[k].as_deref(), &clock, hot);
                }
            }
            if t.cuts.is_empty() {
                let at = pos2(ui.clip_rect().left() + 16.0, row_y(np + k) + ROW * 0.5);
                p.text(at, Align2::LEFT_CENTER, tr("Click here to put this sound into the track"), font(13.0), th.mute);
            }
        }
        if let (Some(b), Some((k, _))) = (take_box, open) {
            self.take_lanes(ui, &p, b, &ruler, sounds[k], waves[k].as_deref(), &clock);
        }
        self.chord_lane(ui, &p, lane_box, &ruler);
        let draft = match self.song.drag {
            Drag::Rule(pull) => ui.input(|i| i.pointer.interact_pos()).and_then(|m| self.pulled(pull, &ruler, m.x)),
            _ => None,
        };
        if let Some(z) = draft.or(self.p.zone) {
            self.draw_zone(ui, &p, &ruler, rect, z);
        }
        if self.song_mode {
            let x = x_of((if self.playing() { self.pos() } else { self.cursor }) as f32 / long);
            p.vline(x, rect.y_range(), Stroke::new(1.5, th.lamp));
            p.add(Shape::convex_polygon(vec![pos2(x - 5.0, rect.top()), pos2(x + 5.0, rect.top()), pos2(x, rect.top() + 7.0)], th.lamp, Stroke::NONE));
        }

        // ---------- Мышь ----------
        let (ptr, copy, add) = ui.input(|i| (i.pointer.clone(), i.modifiers.command, i.modifiers.shift));
        if r.contains_pointer() {
            let z = ui.input(|i| i.zoom_delta());
            if z != 1.0 {
                let keep = ptr.hover_pos().map_or(0.0, |m| m.x - ui.clip_rect().left());
                self.song.rescale(ppb * z, keep);
            }
        }
        let m = ptr.interact_pos().unwrap_or_default();
        let bar_f = ((m.x - rect.left()) / ppb).max(0.0);
        let bar = bar_f as u32;
        let tick_f = bar_f * long;
        let fine = grid(ppb, self.p.meter(), 6.0);
        let to_grid = |t: f32| (t / fine as f32).round().max(0.0) as u32 * fine;
        let box_of = |i: usize, c: &Clip| Rect::from_min_max(pos2(x_of(c.bar as f32) + 0.5, row_y(i) + 2.0), pos2(x_of((c.bar + c.len) as f32) - 0.5, row_y(i) + ROW - 2.0));
        let frame = if let Drag::Frame(from, _) = self.song.drag { Some(Rect::from_two_pos(rect.min + from, m)) } else { None };
        let chosen = self.chosen();
        for (i, c) in &chosen {
            p.rect_stroke(box_of(*i, c), 3, Stroke::new(1.5, th.text), StrokeKind::Inside);
        }
        // Все звуки на экране: номер строки, сам кусок и его прямоугольник.
        let laid: Vec<(usize, Cut, Rect)> = sounds
            .iter()
            .enumerate()
            .flat_map(|(k, i)| self.p.tracks[*i].cuts.iter().map(move |c| (k, *c)))
            .map(|(k, c)| (k, c, ruler.frame(&c, &clock, row_y(np + k))))
            .collect();
        let me_of = |k: usize, c: &Cut| (self.p.tracks[sounds[k]].id, c.id);
        let picked: Vec<Rect> = laid.iter().filter(|(k, c, _)| self.song.cuts.contains(&me_of(*k, c))).map(|x| x.2).collect();
        for b in &picked {
            p.rect_stroke(*b, 3, Stroke::new(1.5, th.text), StrokeKind::Inside);
        }
        if let Some(f) = frame {
            for x in laid.iter().filter(|x| x.2.intersects(f)) {
                p.rect_stroke(x.2, 3, Stroke::new(1.5, th.text), StrokeKind::Inside);
            }
            for (i, x) in self.p.parts.iter().enumerate() {
                x.clips.iter().map(|c| box_of(i, c)).filter(|b| b.intersects(f)).for_each(|b| {
                    p.rect_stroke(b, 3, Stroke::new(1.5, th.text), StrokeKind::Inside);
                });
            }
            p.rect(f, 0, alpha(th.text, 0.08), Stroke::new(1.0, th.text), StrokeKind::Inside);
        }
        let around = chosen.iter().map(|(i, c)| box_of(*i, c)).chain(picked.iter().copied()).reduce(|a, b| a.union(b));
        if self.song.show {
            if let Some(b) = around {
                // Длинный звук целиком не поместится, важно его начало.
                let wide = ui.clip_rect().width() * 0.6;
                ui.scroll_to_rect(Rect::from_min_size(b.min, vec2(b.width().min(wide), b.height())).expand2(vec2(24.0, 0.0)), None);
                self.song.show = false;
                // Внутренняя прокрутка забирает себе обе оси, высоту передаём наружной сами.
                self.song.rise = Some(b);
            }
        }
        let (names, tips) = if chosen.is_empty() && !picked.is_empty() { (SOUND_BAR.0.to_vec(), SOUND_BAR.1.to_vec()) } else { bar_names(&AT_HAND) };
        let bar_on = self.song.framed || !picked.is_empty();
        let bar_at = (bar_on && !self.song.knife && self.song.menu.is_none() && matches!(self.song.drag, Drag::None))
            .then_some(around)
            .flatten()
            .and_then(|b| bar_place(&p, b, field.intersect(ui.clip_rect()), &names, chosen.is_empty()));
        let busy = self.song.menu.is_some() || self.song.typing.is_some() || self.song.harmony.open() || lane_box.contains(m) || take_box.is_some_and(|b| b.contains(m));
        let hot = r.contains_pointer() && ui.clip_rect().contains(m) && !busy && !bar_at.is_some_and(|b| b.contains(m));
        let row = match (m.y - row_y(0), take_box) {
            (_, Some(b)) if b.contains(m) => -1.0,
            (y, Some(b)) if m.y >= b.bottom() => (y - b.height()) / ROW,
            (y, _) => y / ROW,
        }
        .floor();
        // Строка со звуком под мышью, кусок в ней и место, за которое его можно взять.
        let srow = (row >= np as f32 && (row as usize) < np + ns).then(|| row as usize - np);
        let over = laid.iter().rev().find(|x| Some(x.0) == srow && x.2.expand2(vec2(1.0, 2.0)).contains(m)).map(|(k, c, b)| (*k, *c, ruler.side(c, &clock, *b, m)));
        let row = (row >= 0.0 && (row as usize) < np).then_some(row as usize);
        let lane = ((m.y - lane_y(0)) / LANE).floor();
        let lane = (lane >= 0.0 && (lane as usize) < na).then_some(lane as usize);
        let find = |x: &Part| x.clips.iter().position(|c| bar >= c.bar && bar < c.bar + c.len);
        let edge = |c: &Clip| ((c.bar + c.len) as f32 - bar_f) * ppb < 9.0;
        let on_pace = lane.is_some() && lane == paced;
        let ruled = hot && m.y < rect.top() + RULER && self.mic.is_none();
        let pull = if ruled { self.grab_rule(&ruler, m, rect.top(), tick_f) } else { None };
        hint(
            &r,
            if ruled {
                match pull {
                    Some(Pull::Left | Pull::Right) => "Drag to change where the loop starts or ends",
                    Some(Pull::Whole(_)) => "Drag moves the loop, click moves the playhead, right click removes the loop",
                    _ => "Click moves the playhead. Hold and drag to repeat that piece in a loop",
                }
            } else if self.song.knife {
                "Knife: click a sound or a block to cut it there. K or Esc puts the knife away"
            } else if let Some(x) = over {
                x.2.tip()
            } else if srow.is_some() {
                "Click puts the sound here. Hold and drag to select, right click opens a menu"
            } else if on_pace {
                "Tempo line. Click adds a point, double click types the exact tempo, right click removes it"
            } else if lane.is_some() {
                "Click adds a point, drag moves it. Shift turns the grid off, right click removes the point"
            } else {
                "Click places a block, hold and drag to select. The right edge extends, Ctrl+drag copies, right click opens a menu"
            },
        );
        let val = |l: usize| {
            let v = ((lane_y(l) + LANE - 8.0 - m.y) / (LANE - 16.0)).clamp(0.0, 1.0);
            // Темп встаёт на целое число ударов.
            if paced == Some(l) { tempo::value((tempo::ratio(v) * bpm as f64).round() / bpm as f64) } else { v }
        };
        let snap = |bar_f: f32| (bar_f * long / unit as f32).round() as u32 * unit;
        let near = |a: &AutoLane, l: usize| {
            a.pts.iter().position(|q| {
                let y = lane_y(l) + LANE - 8.0 - q.1 * (LANE - 16.0);
                pos2(x_of(q.0 as f32 / long), y).distance(m) < 11.0
            })
        };
        if let (true, true, Some(l)) = (hot, r.double_clicked(), lane.filter(|_| on_pace)) {
            if let Some(k) = near(&self.p.autos[l], l) {
                self.song.typing = Some((l, k, format!("{:.0}", tempo::ratio(self.p.autos[l].pts[k].1) * bpm as f64)));
            }
        }
        // Нож: блок режется по тактам, звук по сетке, с Shift в любом месте.
        let blade = if row.is_some() { bar_f.round() as u32 * self.p.bar() } else if add { tick_f as u32 } else { to_grid(tick_f) };
        if hot {
            if let Some(c) = row.and_then(|i| find(&self.p.parts[i]).map(|k| self.p.parts[i].clips[k])) {
                ui.ctx().set_cursor_icon(if edge(&c) { CursorIcon::ResizeHorizontal } else { CursorIcon::Grab });
            }
            if let Some(x) = over {
                ui.ctx().set_cursor_icon(x.2.cursor());
            }
            if ruled {
                ui.ctx().set_cursor_icon(match pull {
                    Some(Pull::Left | Pull::Right) => CursorIcon::ResizeHorizontal,
                    Some(Pull::Whole(_)) | None => CursorIcon::Grab,
                    _ => CursorIcon::Default,
                });
            }
            let y = srow.map(|k| np + k).or(row).map(row_y);
            if let (true, Some(y)) = (self.song.knife && m.y > rect.top() + RULER, y) {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                p.vline(ruler.x(blade as f64), Rangef::new(y + 2.0, y + ROW - 2.0), Stroke::new(1.5, th.lamp));
            }
        }
        if hot && ptr.primary_pressed() {
            let on_block = row.and_then(|i| find(&self.p.parts[i]).map(|k| (i, k)));
            self.song.drag = if m.y < rect.top() + RULER {
                // Пока идёт запись голоса, место в треке не меняется: иначе голос разойдётся с музыкой.
                match pull {
                    _ if !ruled => Drag::None,
                    Some(x) => Drag::Rule(x),
                    None => Drag::Seek,
                }
            } else if self.song.knife && lane.is_none() {
                if let Some(i) = row {
                    edit::split(&mut self.p.parts[i].clips, blade / long as u32);
                } else if let Some((k, c, _)) = over {
                    let v = &mut self.p.tracks[sounds[k]].cuts;
                    let mut one = vec![c];
                    v.retain(|x| x.id != c.id);
                    tape::split(&mut one, blade, &mut self.p.next_id, &clock);
                    v.extend(one);
                    v.sort_by_key(|x| x.t);
                }
                self.song.clear();
                Drag::None
            } else if let Some((k, c, side)) = over {
                self.pick_track(sounds[k]);
                let me = (self.p.tracks[sounds[k]].id, c.id);
                if add && side == Side::Body {
                    match self.song.cuts.iter().position(|x| *x == me) {
                        Some(q) => drop(self.song.cuts.remove(q)),
                        None => self.song.cuts.push(me),
                    }
                    self.song.framed = true;
                    Drag::None
                } else {
                    if !self.song.cuts.contains(&me) || side != Side::Body {
                        self.song.clear();
                        self.song.cuts = vec![me];
                    }
                    self.grab_blocks(copy && side == Side::Body);
                    if side == Side::Body { Drag::Move(tick_f, Some(c.t)) } else { Drag::Edge(side, m.x) }
                }
            } else if let Some((i, k)) = on_block {
                self.pick_part(i);
                let c = self.p.parts[i].clips[k];
                let me = (self.p.parts[i].id, c.bar);
                if add {
                    // Shift: блок добавляется к выделенным или убирается из них.
                    match self.song.sel.iter().position(|x| *x == me) {
                        Some(q) => drop(self.song.sel.remove(q)),
                        None => self.song.sel.push(me),
                    }
                    self.song.framed = true;
                    Drag::None
                } else {
                    if !self.song.sel.contains(&me) || edge(&c) {
                        self.song.clear();
                        self.song.sel = vec![me];
                    }
                    if edge(&c) {
                        Drag::Size { row: i, clip: k }
                    } else {
                        // Ctrl: оригиналы остаются на месте, едут копии.
                        self.grab_blocks(copy);
                        Drag::Move(tick_f, None)
                    }
                }
            } else if row.is_some() || srow.is_some() {
                Drag::Wait(m - rect.min, add || copy)
            } else if let Some(l) = lane {
                let at = match near(&self.p.autos[l], l) {
                    Some(k) => k,
                    None => {
                        let t = snap(bar_f);
                        let pts = &mut self.p.autos[l].pts;
                        let k = pts.partition_point(|q| q.0 < t);
                        pts.insert(k, (t, val(l)));
                        k
                    }
                };
                Drag::Point { lane: l, at }
            } else {
                Drag::Wait(m - rect.min, add || copy)
            };
        }
        if ruled && r.secondary_clicked() {
            self.song.menu = Some(Menu { at: m, on: Some(On::Ruler), tick: bar * self.p.bar() });
        }
        if hot && ptr.secondary_pressed() && m.y >= rect.top() + RULER {
            self.song.drag = if lane.is_some() { Drag::Erase } else { Drag::Right(m - rect.min) };
        }
        if let Drag::Right(from) = self.song.drag {
            if (m - (rect.min + from)).length() > 5.0 {
                self.song.drag = Drag::Erase;
            }
        }
        if let Drag::Wait(from, keep) = self.song.drag {
            if (m - (rect.min + from)).length() > 5.0 {
                self.song.drag = Drag::Frame(from, keep);
            }
        }
        match self.song.drag {
            Drag::Wait(..) | Drag::Frame(..) | Drag::Right(_) | Drag::Rule(_) => {}
            Drag::Move(from, lead) => {
                let d = match lead.filter(|_| self.song.orig.is_empty()) {
                    // Щелчок без движения ничего не сдвигает, даже если звук стоит не по сетке.
                    Some(_) if ((tick_f - from) * ruler.px).abs() < 3.0 => 0,
                    Some(_) if add => (tick_f - from) as i64,
                    Some(l) => to_grid(l as f32 + tick_f - from) as i64 - l as i64,
                    None => (bar as i64 - (from / long) as i64) * long as i64,
                };
                if ptr.delta().x != 0.0 || !ptr.any_down() {
                    let d = self.put_blocks(d);
                    if !ptr.any_down() {
                        self.drag_takes(d);
                    }
                }
            }
            Drag::Edge(side, from) => {
                let list = self.song.cuts_orig.clone();
                let moved = (m.x - from).abs() > 2.0;
                if let Some((i, c)) = list.first().filter(|_| ptr.delta().x != 0.0 || !ptr.any_down()) {
                    let whole = self.whole(*i).unwrap_or(c.from + c.secs);
                    let at = if add { tick_f as u32 } else { to_grid(tick_f) };
                    let mut x = *c;
                    match side {
                        _ if !moved => {}
                        Side::Left => x.trim_left(at, &clock),
                        Side::Right => x.trim_right(at as f64, whole, &clock),
                        Side::Stretch => x.stretch(at.max(c.t + STEP) as f64, &clock),
                        _ => x.fade = ruler.fade_to(c, &clock, side, m.x),
                    }
                    if x == *c {
                        self.put_blocks(0);
                    } else {
                        self.lay_cuts(&[(*i, x)]);
                    }
                }
            }
            Drag::Size { row, clip } => {
                if let Some(c) = self.p.parts[row].clips.get_mut(clip) {
                    c.len = ((bar_f - c.bar as f32).round().max(1.0) as u32).min(1000);
                }
            }
            Drag::Point { lane, at } => {
                let free = ui.input(|i| i.modifiers.shift);
                if let Some(a) = self.p.autos.get_mut(lane) {
                    let lo = if at > 0 { a.pts[at - 1].0 } else { 0 };
                    let hi = a.pts.get(at + 1).map_or(u32::MAX, |q| q.0);
                    let t = if free { (bar_f * long) as u32 } else { snap(bar_f) };
                    if let Some(q) = a.pts.get_mut(at) {
                        *q = (t.clamp(lo, hi), val(lane));
                    }
                }
            }
            Drag::Seek => {
                if ptr.delta().x != 0.0 {
                    self.seek_song(&ruler, m.x);
                }
            }
            Drag::Erase => {
                if let Some(i) = row {
                    if let Some(k) = find(&self.p.parts[i]) {
                        self.p.parts[i].clips.remove(k);
                    }
                }
                if let Some((k, c, _)) = over {
                    self.p.tracks[sounds[k]].cuts.retain(|x| x.id != c.id);
                }
                if let Some(l) = lane {
                    if let Some(k) = near(&self.p.autos[l], l) {
                        if self.p.autos[l].pts.len() > 1 {
                            self.p.autos[l].pts.remove(k);
                        }
                    }
                }
            }
            Drag::None => {}
        }
        if !ptr.any_down() {
            match self.song.drag {
                Drag::Rule(pull) => self.drop_rule(pull, &ruler, m.x),
                Drag::Size { row, clip } => tidy(&mut self.p.parts[row].clips, clip),
                Drag::Right(_) => {
                    let on_block = row.and_then(|i| find(&self.p.parts[i]).map(|k| (i, k)));
                    if let Some((i, k)) = on_block {
                        self.pick_part(i);
                        let me = (self.p.parts[i].id, self.p.parts[i].clips[k].bar);
                        if !self.song.sel.contains(&me) {
                            self.song.clear();
                            self.song.sel = vec![me];
                        }
                        self.song.framed = true;
                    }
                    let tick = if srow.is_some() { to_grid(tick_f) } else { bar * self.p.bar() }.min(1999 * self.p.bar());
                    if let Some((k, c, _)) = over {
                        self.pick_track(sounds[k]);
                        let me = (self.p.tracks[sounds[k]].id, c.id);
                        if !self.song.cuts.contains(&me) {
                            self.song.clear();
                            self.song.cuts = vec![me];
                        }
                        // Ползунки меню показывают кусок под мышью, он и становится первым.
                        self.song.cuts.sort_by_key(|x| *x != me);
                        self.open_cut_menu(m, tick);
                    } else {
                        self.song.menu = Some(Menu { at: m, on: on_block.map(|x| On::Block(x.0)), tick });
                    }
                }
                Drag::Wait(_, true) => {}
                Drag::Wait(..) if self.song.any() && (self.song.framed || !self.song.cuts.is_empty()) => self.song.clear(),
                Drag::Wait(..) if srow.is_some() => {
                    let at = to_grid(tick_f - fine as f32 * 0.5);
                    if self.whole(sounds[srow.unwrap_or(0)]).is_none() {
                        self.note(tr("The sound file is missing. Choose it again on the Sound tab"), true);
                    } else if at < 2000 * self.p.bar() {
                        // Издалека звук встаёт на начало такта, вблизи ровно под мышь.
                        let at = at / grid(ppb, self.p.meter(), 24.0) * grid(ppb, self.p.meter(), 24.0);
                        self.place_sound(sounds[srow.unwrap_or(0)], at);
                    }
                }
                Drag::Wait(..) => {
                    if let Some(i) = row {
                        self.pick_part(i);
                        self.place_block(i, bar);
                    }
                }
                Drag::Frame(from, keep) => {
                    let f = Rect::from_two_pos(rect.min + from, m);
                    if !keep {
                        self.song.clear();
                    }
                    for (k, c, _) in laid.iter().filter(|x| x.2.intersects(f)) {
                        let me = (self.p.tracks[sounds[*k]].id, c.id);
                        if !self.song.cuts.contains(&me) {
                            self.song.cuts.push(me);
                        }
                    }
                    for (i, x) in self.p.parts.iter().enumerate() {
                        for c in x.clips.iter().filter(|c| box_of(i, c).intersects(f)) {
                            if !self.song.sel.contains(&(x.id, c.bar)) {
                                self.song.sel.push((x.id, c.bar));
                            }
                        }
                    }
                    self.song.framed = self.song.any();
                }
                _ => {}
            }
            self.song.drag = Drag::None;
        }
        self.p.autos.retain(|a| !a.pts.is_empty());
        if let Some(b) = bar_at {
            let sound = chosen.is_empty() && !picked.is_empty();
            match action_bar(ui, &th, b, &names, &tips) {
                Some(0) if sound => {
                    let at = pos2(b.left(), around.map_or(b.bottom(), |a| a.bottom()) + 4.0);
                    self.open_cut_menu(at, 0);
                }
                Some(1) if sound => self.split_cuts(),
                Some(k) if sound => self.song_edit([Edit::Double, Edit::Copy, Edit::Delete][k - 2]),
                Some(k) => self.song_edit(AT_HAND[k]),
                None => {}
            }
        }
        self.block_menu(ui);
        self.chord_menu(ui);
        self.type_pace(ui, |q| pos2(x_of(q.0 as f32 / long), lane_y(paced.unwrap_or(0)) + LANE - 8.0 - q.1 * (LANE - 16.0)));
    }

    /// Поле для точного темпа у точки линии.
    fn type_pace(&mut self, ui: &mut Ui, at: impl Fn(&(u32, f32)) -> Pos2) {
        let Some((l, k, mut s)) = self.song.typing.take() else { return };
        let bpm = self.p.bpm;
        let Some(q) = self.p.autos.get_mut(l).filter(|a| a.target == Target::Tempo).and_then(|a| a.pts.get_mut(k)) else { return };
        let b = Rect::from_center_size(at(q) + vec2(28.0, 0.0), vec2(56.0, 26.0));
        let id = ui.scope_id().with("pace");
        let mut u = ui.new_child(UiBuilder::new().max_rect(b));
        let e = u.add(TextEdit::singleline(&mut s).font(font(14.0)).align(Align2::CENTER_CENTER).desired_width(48.0));
        if !ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
            e.request_focus();
            select_all(ui, e.id, &s);
            ui.data_mut(|d| d.insert_temp(id, true));
        } else if e.lost_focus() || !e.has_focus() {
            ui.data_mut(|d| d.remove::<bool>(id));
            if let (Ok(v), false) = (s.trim().replace(',', ".").parse::<f32>(), ui.input(|i| i.key_pressed(Key::Escape))) {
                if v.is_finite() {
                    let ratio = v as f64 / bpm as f64;
                    q.1 = tempo::value(ratio);
                    if !(0.499..=1.501).contains(&ratio) {
                        self.note(t!("Here the tempo goes from {} to {}. For more, change the main tempo at the top", (bpm * 0.5).round(), (bpm * 1.5).round()), true);
                    }
                }
            }
            return;
        }
        self.song.typing = Some((l, k, s));
    }

    /// Последние два такта плавно замедляются.
    pub fn slow_ending(&mut self) {
        if tempo::slow_end(&mut self.p) {
            self.tab = Tab::Song;
            self.note(tr("The last two bars now slow down. Move the points on the tempo line to change it"), false);
        } else {
            self.note(tr("Place some blocks in Arrange first"), true);
        }
    }

    /// Меню правой кнопки. На блоке: что сделать с ним и с остальными выделенными, на пустом месте: вставка.
    fn block_menu(&mut self, ui: &mut Ui) {
        let Some(Menu { at, on, tick }) = self.song.menu else { return };
        let bar = tick / self.p.bar();
        let mut open = true;
        let popup = Popup::new(ui.scope_id().with("block-menu"), ui.ctx().clone(), at, ui.layer_id()).kind(PopupKind::Menu);
        popup.close_behavior(PopupCloseBehavior::CloseOnClickOutside).open_bool(&mut open).show(|ui| {
            if let Some(On::Cut(i, id)) = on {
                return self.cut_menu(ui, i, id, tick);
            }
            ui.set_width(230.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some(On::Ruler) = on {
                return self.rule_menu(ui, tick);
            }
            if let Some(On::Block(i)) = on {
                if item(ui, "Open in the piano roll") {
                    self.pick_part(i);
                    self.open_tab(Tab::Notes);
                    ui.close();
                }
                if self.p.parts[i].clips.iter().any(|c| bar > c.bar && bar < c.bar + c.len) && item(ui, "Split here") {
                    edit::split(&mut self.p.parts[i].clips, bar);
                    ui.close();
                }
                if item_key(ui, "Loop the selection", "Ctrl+R") {
                    self.loop_chosen();
                    ui.close();
                }
                ui.separator();
                for (e, name, keys) in [(Edit::Copy, "Copy", "Ctrl+C"), (Edit::Cut, "Cut", "Ctrl+X"), (Edit::Double, "Duplicate", "Ctrl+D"), (Edit::Delete, "Delete", "Del")] {
                    if item_key(ui, name, keys) {
                        self.song_edit(e);
                        ui.close();
                    }
                }
            } else {
                if !(self.song.buf.is_empty() && self.song.cuts_buf.is_empty()) && item(ui, "Paste here") {
                    self.song.at = Some(tick);
                    self.song_edit(Edit::Paste);
                    ui.close();
                }
                if item_key(ui, "Select all", "Ctrl+A") {
                    self.song_key(Key::A, Modifiers::COMMAND);
                    ui.close();
                }
            }
        });
        if !open {
            self.song.menu = None;
        }
    }

    /// Щелчок по пустому месту дорожки: блок встаёт ровно по длине паттерна.
    fn place_block(&mut self, i: usize, bar: u32) {
        let x = &mut self.p.parts[i];
        if bar >= 2000 || x.clips.iter().any(|c| bar >= c.bar && bar < c.bar + c.len) {
            return;
        }
        let next = x.clips.iter().map(|c| c.bar).filter(|b| *b > bar).min().unwrap_or(u32::MAX);
        let start = bar / x.bars * x.bars;
        let start = if x.clips.iter().any(|c| start < c.bar + c.len && start >= c.bar) { bar } else { start };
        x.clips.push(Clip { bar: start, len: x.bars.min(next - start).max(1), off: 0 });
        self.song.clear();
        self.song.sel = vec![(self.p.parts[i].id, start)];
        self.song.born = Some((self.p.parts[i].id, start, Instant::now()));
    }

    fn clip_picture(&self, p: &Painter, r: Rect, x: &Part, ink: Color32) {
        if r.width() < 10.0 {
            return;
        }
        // Показываем самую «говорящую» дорожку: сначала мелодии, потом ударные.
        // Эффекты и нарезки в паттерне второстепенны, их берём, только если больше ничего нет.
        let find = |fx: bool| {
            let mut v = self.p.tracks.iter().rev().filter(|t| t.inst.kind != InstKind::Drum && catalog::is_sample(&t.inst.sample) == fx);
            v.find_map(|t| x.notes.get(&t.id).filter(|v| !v.is_empty()))
        };
        let best = find(false).or_else(|| find(true));
        if let Some(v) = best {
            mini_notes(p, r, v, x.ticks(self.p.bar()), ink);
            return;
        }
        let rows: Vec<&Vec<Note>> = self.p.tracks.iter().filter_map(|t| x.notes.get(&t.id)).filter(|v| !v.is_empty()).collect();
        let h = (r.height() / rows.len().max(1) as f32).min(6.0);
        let ticks = x.ticks(self.p.bar());
        for (k, v) in rows.iter().enumerate() {
            for n in v.iter() {
                let q = pos2(r.left() + n.t as f32 / ticks as f32 * r.width(), r.top() + k as f32 * h);
                p.rect_filled(Rect::from_min_size(q, vec2((r.width() / (ticks / STEP) as f32 - 0.6).max(1.5), h - 1.0)), 0, ink);
            }
        }
    }
}

/// Сдвинутый блок главный: остальные укорачиваются или исчезают, чтобы части не звучали дважды.
fn tidy(clips: &mut Vec<Clip>, main: usize) {
    let Some(m) = clips.get(main).copied() else { return };
    let (a, b) = (m.bar, m.bar + m.len);
    let mut out = vec![m];
    for (i, c) in clips.iter().enumerate() {
        if i == main {
            continue;
        }
        let (s, e) = (c.bar, c.bar + c.len);
        if e <= a || s >= b {
            out.push(*c);
            continue;
        }
        if s < a {
            out.push(Clip { bar: s, len: a - s, off: c.off });
        }
        if e > b {
            out.push(Clip { bar: b, len: e - b, off: c.off + b - s });
        }
    }
    out.sort_by_key(|c| c.bar);
    *clips = out;
}
