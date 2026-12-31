//! Повтор куска: полоса на линейке вкладки «Arrange».
use super::clips::Ruler;
use super::song::{RULER, grid};
use super::*;

/// За что взялись на линейке.
#[derive(Clone, Copy, PartialEq)]
pub enum Pull {
    /// Щелчок переставит курсор, протяжка обведёт новый кусок. Здесь тик, с которого начали, и точка экрана.
    New(f32, f32),
    Left,
    Right,
    /// Кусок едет целиком: тик, за который взялись.
    Whole(f32),
}

impl App {
    /// Кусок, который сейчас играет по кругу.
    pub fn zone_on(&self) -> Option<Zone> {
        self.p.zone.filter(|z| z.on)
    }

    /// Ставит курсор и игру на место в треке.
    pub fn jump(&mut self, tick: f64) {
        self.cursor = tick;
        self.send(Cmd::Seek(tick));
        self.shared.set_pos(tick);
    }

    /// Меняет кусок. Если курсор остался снаружи, он встаёт на начало: пробел сразу играет выбранное.
    pub fn set_zone(&mut self, z: Option<Zone>) {
        self.p.zone = z;
        self.p.fix_zone();
        let Some(z) = self.zone_on() else { return };
        if !self.song_mode {
            self.set_song_mode(true);
        }
        let here = if self.playing() { self.pos() } else { self.cursor };
        if here < z.t as f64 || here >= z.end as f64 {
            self.jump(z.t as f64);
        }
    }

    pub fn flip_zone(&mut self) {
        self.set_zone(self.p.zone.map(|z| Zone { on: !z.on, ..z }));
    }

    /// Повторяет выделенное. Без выделения включает и выключает кусок на линейке.
    pub fn loop_chosen(&mut self) {
        let (long, clock) = (self.p.bar(), Clock::new(&self.p));
        let blocks = self.chosen().into_iter().map(|(_, c)| (c.bar * long, (c.bar + c.len) * long));
        // Звук может начинаться где угодно, круг всё равно идёт целыми тактами.
        let sounds = self.chosen_cuts().into_iter().map(|(_, c)| (c.t / long * long, ((c.end(&clock) - 0.5).max(0.0) as u32 / long + 1) * long));
        match blocks.chain(sounds).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) {
            Some((t, end)) => self.set_zone(Some(Zone { t, end, on: true })),
            None if self.p.zone.is_some() => self.flip_zone(),
            None => self.note(tr("Drag along the ruler above the track to mark the piece that should repeat"), true),
        }
    }

    /// За что взялась мышь на линейке. `None` значит за сам курсор.
    pub fn grab_rule(&self, ruler: &Ruler, m: Pos2, top: f32, tick: f32) -> Option<Pull> {
        let near = |t: f64, room: f32| (ruler.x(t) - m.x).abs() < room;
        if self.song_mode && m.y < top + 10.0 && near(if self.playing() { self.pos() } else { self.cursor }, 7.0) {
            return None;
        }
        Some(match self.p.zone {
            Some(z) if near(z.t as f64, 6.0) => Pull::Left,
            Some(z) if near(z.end as f64, 6.0) => Pull::Right,
            Some(z) if tick >= z.t as f32 && tick < z.end as f32 => Pull::Whole(tick),
            _ => Pull::New(tick, m.x),
        })
    }

    /// Каким станет кусок, если отпустить мышь сейчас. `None` значит, что мышь ещё не сдвинули.
    pub fn pulled(&self, pull: Pull, ruler: &Ruler, x: f32) -> Option<Zone> {
        let step = grid(ruler.px * self.p.bar() as f32, self.p.meter(), 24.0) as f32;
        let tick = ((x - ruler.left) / ruler.px).max(0.0);
        let line = (tick / step).round() * step;
        match (pull, self.p.zone) {
            (Pull::New(from, px), _) => ((x - px).abs() > 5.0).then(|| {
                let (a, b) = (from.min(tick), from.max(tick));
                Zone { t: ((a / step).floor() * step) as u32, end: ((b / step).ceil() * step) as u32, on: true }
            }),
            (Pull::Left, Some(z)) => Some(Zone { t: line.min(z.end as f32 - step).max(0.0) as u32, on: true, ..z }),
            (Pull::Right, Some(z)) => Some(Zone { end: line.max(z.t as f32 + step) as u32, on: true, ..z }),
            (Pull::Whole(from), Some(z)) => {
                let d = ((((tick - from) / step).round() * step) as i64).max(-(z.t as i64));
                (d != 0).then(|| Zone { t: (z.t as i64 + d) as u32, end: (z.end as i64 + d) as u32, on: true })
            }
            _ => None,
        }
    }

    /// Мышь отпустили: протяжка меняет кусок, щелчок переставляет курсор.
    pub fn drop_rule(&mut self, pull: Pull, ruler: &Ruler, x: f32) {
        match self.pulled(pull, ruler, x) {
            Some(z) if Some(z) != self.p.zone => {
                let first = self.p.zone.is_none();
                self.set_zone(Some(z));
                if first {
                    self.note(tr("This piece now plays in a loop. Drag its edges to change it, right click removes it"), false);
                }
            }
            Some(_) => {}
            None => self.seek_song(ruler, x),
        }
    }

    /// Ставит курсор под мышь. Издалека он встаёт на такты, вблизи на доли и шестнадцатые.
    pub fn seek_song(&mut self, ruler: &Ruler, x: f32) {
        let step = grid(ruler.px * self.p.bar() as f32, self.p.meter(), 24.0);
        let end = (self.p.song_bars() * self.p.bar()).max(self.p.zone.map_or(0, |z| z.end));
        let tick = ((x - ruler.left) / ruler.px).max(0.0);
        let t = ((tick / step as f32) as u32 * step).min(end.saturating_sub(step)) as f64;
        if !self.song_mode {
            self.set_song_mode(true);
        }
        if self.cursor != t || self.playing() {
            self.jump(t);
        }
    }

    /// Полоса на линейке. Пока кусок играет, остальной трек чуть темнее.
    pub fn draw_zone(&self, ui: &Ui, p: &Painter, ruler: &Ruler, rect: Rect, z: Zone) {
        let th = self.th();
        let (a, b, top) = (ruler.x(z.t as f64), ruler.x(z.end as f64), rect.top());
        let ink = if z.on { th.lamp } else { th.mute };
        let band = Rect::from_min_max(pos2(a, top), pos2(b, top + RULER));
        p.rect_filled(band, 2, alpha(ink, if z.on { 0.16 } else { 0.1 }));
        p.rect_filled(Rect::from_min_max(pos2(a, band.bottom() - 4.0), band.max), 1, ink);
        for x in [a + 1.0, b - 1.0] {
            p.vline(x, Rangef::new(top + 8.0, band.bottom()), Stroke::new(2.0, ink));
        }
        if z.on {
            let field = rect.with_min_y(band.bottom());
            for side in [field.with_max_x(a), field.with_min_x(b)].into_iter().filter(|x| x.width() > 0.0) {
                p.rect_filled(side, 0, alpha(th.well, 0.5));
            }
        }
        mark(ui.ctx(), "loop piece", band);
    }

    /// Меню правой кнопки на линейке.
    pub fn rule_menu(&mut self, ui: &mut Ui, tick: u32) {
        if let Some(z) = self.p.zone {
            if item_key(ui, if z.on { "Turn the loop off" } else { "Turn the loop on" }, "Ctrl+R") {
                self.flip_zone();
                ui.close();
            }
            if item(ui, "Remove the loop") {
                self.set_zone(None);
                ui.close();
            }
        }
        if self.song.any() && item(ui, "Loop the selection") {
            self.loop_chosen();
            ui.close();
        }
        if item(ui, "Loop 4 bars from here") {
            self.set_zone(Some(Zone { t: tick, end: tick + 4 * self.p.bar(), on: true }));
            ui.close();
        }
    }
}