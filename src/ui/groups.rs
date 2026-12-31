//! Группы на пульте и перенос эффектов между полосами.
use super::*;
use crate::groups::{FLAT, GROUPS};

impl App {
    /// Полосы дорожек в том порядке, в котором они стоят на пульте: группа впереди своих дорожек.
    pub fn strips(&self) -> Vec<Strip> {
        let mut v = vec![];
        for (i, t) in self.p.tracks.iter().enumerate() {
            let Some(g) = self.p.group_at(t) else {
                v.push(Strip::Track(i));
                continue;
            };
            if v.contains(&Strip::Group(g)) {
                continue;
            }
            v.push(Strip::Group(g));
            if !self.folded.contains(&self.p.groups[g].id) {
                v.extend(self.members(g).into_iter().map(Strip::Track));
            }
        }
        v
    }

    /// Номера дорожек группы.
    pub fn members(&self, g: usize) -> Vec<usize> {
        let id = self.p.groups[g].id;
        (0..self.p.tracks.len()).filter(|i| self.p.tracks[*i].group == id).collect()
    }

    pub fn fold(&mut self, g: usize) {
        let id = self.p.groups[g].id;
        if self.folded.contains(&id) { self.folded.retain(|x| *x != id) } else { self.folded.push(id) }
    }

    /// Общая черта под полосами одной группы. `gap` это расстояние между полосами.
    pub fn group_line(&self, ui: &Ui, s: Strip, rect: Rect, gap: f32) {
        let (g, from) = match s {
            Strip::Group(g) => (Some(g), rect.left() + 6.0),
            Strip::Track(i) => (self.p.group_at(&self.p.tracks[i]), rect.left() - gap),
            _ => (None, 0.0),
        };
        if let Some(g) = g {
            ui.painter().hline(Rangef::new(from, rect.right() - 6.0), rect.bottom() - 2.5, Stroke::new(2.0, col(self.p.groups[g].color)));
        }
    }

    /// Ударные, которые ещё не собраны в группу.
    fn loose_drums(&self) -> Vec<usize> {
        let t = &self.p.tracks;
        (0..t.len()).filter(|i| t[*i].inst.kind == InstKind::Drum && self.p.group_at(&t[*i]).is_none()).collect()
    }

    /// Кнопка в шапке микшера. Есть, только пока есть что собирать.
    pub fn drums_button(&mut self, ui: &mut Ui) {
        let v = self.loose_drums();
        if v.len() < 2 || self.p.groups.len() >= GROUPS {
            return;
        }
        let r = btn(ui, &self.th(), "Group the drums", Look::Key);
        hint(&r, "Puts all drums behind one fader, so they get louder, quieter and effects together");
        if r.clicked() {
            self.make_group("Drums", 0, &v);
        }
    }

    fn make_group(&mut self, name: &str, color: usize, tracks: &[usize]) {
        if let Some(g) = self.p.add_group(name, color, tracks) {
            self.strip = Strip::Group(g);
            self.note(tr("The group is ready. Its fader and effects work on all its tracks at once"), false);
        }
    }

    /// Вложенное меню дорожки: в какую группу её поставить.
    fn group_rows(&mut self, ui: &mut Ui, i: usize) {
        let th = self.th();
        ui.set_width(210.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        let now = self.p.tracks[i].group;
        for (id, name) in self.p.groups.iter().map(|g| (g.id, tr(&g.name).to_string())).collect::<Vec<_>>() {
            if choice(ui, &th, &name, now == id) {
                self.p.tracks[i].group = id;
                ui.close();
            }
        }
        if self.p.groups.len() < GROUPS && item(ui, "New group") {
            let k = self.p.groups.len();
            self.make_group(&t!("Group {}", k + 1), 1 + k * 4 % 9, &[i]);
            ui.close();
        }
        if now != 0 && item(ui, "Take out of the group") {
            self.p.tracks[i].group = 0;
            ui.close();
        }
    }

    /// Строки, которые есть в меню дорожки: группа и эффекты.
    pub fn mix_rows(&mut self, ui: &mut Ui, i: usize) {
        let r = item_more(ui, "Group");
        eframe::egui::containers::menu::SubMenu::default().show(ui, &r, |ui| self.group_rows(ui, i));
        let frozen = self.p.tracks[i].frozen;
        if item(ui, if frozen { "Unfreeze" } else { "Freeze" }) {
            self.freeze(i, !frozen);
            ui.close();
        }
        if !self.p.chords.is_empty() && crate::chords::tonal(&self.p.tracks[i]) {
            let follow = self.p.tracks[i].follow;
            if item(ui, if follow { "Do not follow the chords" } else { "Follow the chords" }) {
                self.p.tracks[i].follow = !follow;
                ui.close();
            }
        }
        self.fx_rows(ui, Strip::Track(i));
    }

    /// Меню полосы на пульте.
    pub fn strip_menu(&mut self, ui: &mut Ui, s: Strip) {
        match s {
            Strip::Track(i) => self.track_menu(ui, i),
            Strip::Group(g) => {
                ui.set_width(250.0);
                if item(ui, "Rename") {
                    self.rename = Some((Named::Group(g), tr(&self.p.groups[g].name).into()));
                    ui.close();
                }
                let folded = self.folded.contains(&self.p.groups[g].id);
                if item(ui, if folded { "Show its tracks" } else { "Hide its tracks" }) {
                    self.fold(g);
                    ui.close();
                }
                Self::color_row(ui, &mut self.p.groups[g].color);
                ui.separator();
                self.fx_rows(ui, s);
                if item(ui, "Ungroup") {
                    for i in self.members(g) {
                        self.p.tracks[i].group = 0;
                    }
                    ui.close();
                }
            }
            _ => {
                ui.set_width(250.0);
                self.fx_rows(ui, s);
            }
        }
    }

    /// Есть ли что показать в меню шины или мастера.
    pub fn has_menu(&mut self, s: Strip) -> bool {
        matches!(s, Strip::Track(_) | Strip::Group(_)) || !self.fx_clip.is_empty() || !self.fx_mut(s).is_empty()
    }

    fn fx_rows(&mut self, ui: &mut Ui, s: Strip) {
        if !self.fx_mut(s).is_empty() && item(ui, "Copy effects") {
            self.copy_fx(s, None);
            ui.close();
        }
        if !self.fx_clip.is_empty() && item_raw(ui, &t!("Paste effects: {}", self.fx_clip.len()), "", "Paste effects") {
            self.paste_fx(s);
            ui.close();
        }
    }

    /// Кнопки «Copy» и «Paste» рядом с эффектами полосы.
    pub fn fx_keys(&mut self, ui: &mut Ui, s: Strip) {
        let th = self.th();
        if !self.fx_mut(s).is_empty() {
            let r = btn(ui, &th, "Copy", Look::Key);
            hint(&r, "Copies all effects of this strip, to paste them on another one");
            if r.clicked() {
                self.copy_fx(s, None);
            }
        }
        if !self.fx_clip.is_empty() {
            let r = btn(ui, &th, "Paste", Look::Key);
            hint(&r, t!("Adds the copied effects here: {}", self.fx_clip.iter().map(|f| tr(f.title())).collect::<Vec<_>>().join(", ")));
            if r.clicked() {
                self.paste_fx(s);
            }
        }
    }

    pub fn copy_fx(&mut self, s: Strip, one: Option<usize>) {
        // Настройки плагина живут в самом плагине: сначала забираем их.
        self.pull_plugs(true);
        let v = self.fx_mut(s);
        self.fx_clip = match one {
            Some(i) => v.get(i).cloned().into_iter().collect(),
            None => v.clone(),
        };
        let names = self.fx_clip.iter().map(|f| tr(f.title())).collect::<Vec<_>>().join(", ");
        self.note(t!("Copied: {}. Choose another track and press Paste", names), false);
    }

    fn paste_fx(&mut self, s: Strip) {
        let mut v = self.fx_clip.clone();
        for f in &mut v {
            f.uid = self.p.new_id();
        }
        self.plugs.fresh = v.first().map(|f| f.uid);
        self.note(t!("Effects added: {}", v.len()), false);
        self.fx_mut(s).extend(v);
        self.done[3] = true;
    }

    /// Громкость группы по умолчанию и её цель автоматизации.
    pub fn strip_target(&self, s: Strip) -> (f32, Option<Target>) {
        match s {
            Strip::Track(i) => (0.75, Some(Target::TrackVol(self.p.tracks[i].id))),
            Strip::Group(g) => (FLAT, Some(Target::GroupVol(self.p.groups[g].id))),
            Strip::Bus(_) => (0.8, None),
            Strip::Master => (0.8, Some(Target::MasterVol)),
        }
    }
}
/// Меню эффекта: правый щелчок по его имени. Возвращает, просят ли его скопировать.
pub fn fx_card_menu(r: &Response) -> bool {
    let mut copy = false;
    r.context_menu(|ui| {
        ui.set_width(200.0);
        copy = item(ui, "Copy this effect");
        if copy {
            ui.close();
        }
    });
    copy
}