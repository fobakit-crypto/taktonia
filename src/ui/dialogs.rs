//! Стартовое окно, меню «Файл», экспорт, вопросы и подсказки для новичка.
use super::*;

impl App {
    /// Слева команды, справа последние проекты с картинками.
    pub fn file_menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.look_at_files(&ctx);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.vertical(|ui| {
                ui.set_width(290.0);
                self.file_commands(ui);
            });
            ui.vertical(|ui| {
                ui.set_width(270.0);
                self.file_recent(ui);
            });
        });
    }

    fn file_commands(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut close = true;
        if item_key(ui, "New track", "Ctrl+N") {
            self.guard(After::New);
        } else if item_key(ui, "Open", "Ctrl+O") {
            self.show_files();
        } else if item_key(ui, "Save", "Ctrl+S") {
            self.save(false);
        } else if item_key(ui, "Save as", "Ctrl+Shift+S") {
            self.save(true);
        } else if item(ui, "Earlier versions") {
            self.versions = Some(io::versions(&io::versions_dir()));
        } else if Self::autosave_path().exists() && item(ui, "Restore last session") {
            self.pending = Some(Self::autosave_path());
            self.guard(After::File);
        } else if item_key(ui, "Undo", "Ctrl+Z") {
            self.do_undo(true);
        } else if item_key(ui, "Redo", "Ctrl+Y") {
            self.do_undo(false);
        } else {
            close = false;
        }
        ui.separator();
        let mut also = true;
        if item(ui, "Export track to MP3") {
            self.export_mp3();
        } else if item(ui, "Export track to WAV") {
            self.export_wav();
        } else if item(ui, "Export each instrument to WAV") {
            self.export_stems();
        } else if item(ui, "Export notes to MIDI") {
            self.export_midi();
        } else {
            also = false;
        }
        ui.separator();
        let mut last = true;
        if item(ui, "Import a sound") {
            self.pick_wav(None);
        } else if item(ui, "Import a MIDI file") {
            if let Some(f) = ask_file(|d| d.add_filter("MIDI", &["mid", "midi"]).pick_file()) {
                self.pending = Some(f);
                self.guard(After::File);
            }
        } else {
            last = false;
        }
        if close || also || last {
            ui.close();
        }
    }

    /// Копии, которые программа откладывала сама. Открытая копия ничего не перезаписывает.
    fn versions_window(&mut self, ctx: &Context) {
        let th = self.th();
        let Some(list) = self.versions.take() else { return };
        let mut open = true;
        let m = Modal::new(Id::unique("versions")).frame(self.modal()).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            title(ui, "Earlier versions", 18.0);
            label(ui, "Copies appear every five minutes of work, before each save, and when you leave without saving", 13.0, th.dim);
            ui.add_space(8.0);
            if list.is_empty() {
                label(ui, "No copies yet. The first one appears after five minutes of work", 13.5, th.mute);
            }
            ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let now = io::now_secs();
                for (k, x) in list.iter().enumerate() {
                    let name = fit(ui.painter(), &x.name, font(14.0), 270.0);
                    if item_raw(ui, &name, &ago(now.saturating_sub(x.at)), &format!("version {k}")) {
                        self.pending = Some(x.path.clone());
                        self.guard(After::File);
                        open = false;
                    }
                }
            });
            ui.add_space(8.0);
            if btn(ui, &th, "Cancel", Look::Key).clicked() {
                open = false;
            }
        });
        if open && !m.should_close() {
            self.versions = Some(list);
        }
    }
    fn has_music(&mut self) -> bool {
        let ok = !self.p.silent();
        if !ok {
            self.note(tr("Nothing to export yet: place at least one note"), true);
        }
        ok
    }

    fn export_wav(&mut self) {
        if !self.has_music() {
            return;
        }
        let _ = std::fs::create_dir_all(io::home());
        let file = ask_file(|d| d.add_filter(tr("WAV audio"), &["wav"]).set_directory(io::home()).set_file_name(format!("{}.wav", tr(&self.p.name))).save_file());
        if let Some(file) = file {
            self.export_wav_to(file);
        }
    }

    fn export_mp3(&mut self) {
        if !self.has_music() {
            return;
        }
        let _ = std::fs::create_dir_all(io::home());
        let file = ask_file(|d| d.add_filter("MP3", &["mp3"]).set_directory(io::home()).set_file_name(format!("{}.mp3", tr(&self.p.name))).save_file());
        if let Some(file) = file {
            self.export_mp3_to(file);
        }
    }

    pub fn export_mp3_to(&mut self, file: PathBuf) {
        self.done[4] = true;
        self.spawn("Exporting the track", move |s, prog, cancel| {
            let Some(v) = render(s, 44100.0, prog, cancel) else { return Done::Err(tr("Export cancelled").into()) };
            let tick = |k: f32| {
                prog.store((950.0 + k * 50.0) as u32, Relaxed);
                !cancel.load(Relaxed)
            };
            match media::write_mp3(&file, &v, 44100, &tick) {
                Ok(true) => Done::Msg(t!("Exported: {}", file.display())),
                Ok(false) => Done::Err(tr("Export cancelled").into()),
                Err(e) => Done::Err(e),
            }
        });
    }

    pub fn export_wav_to(&mut self, file: PathBuf) {
        self.done[4] = true;
        self.spawn("Exporting the track", move |s, prog, cancel| match render(s, 44100.0, prog, cancel) {
            Some(v) => match io::write_safe(&file, &io::wav_bytes(&v, 44100)) {
                Ok(()) => Done::Msg(t!("Exported: {}", file.display())),
                Err(e) => Done::Err(e),
            },
            None => Done::Err(tr("Export cancelled").into()),
        });
    }

    fn export_stems(&mut self) {
        if !self.has_music() {
            return;
        }
        if let Some(dir) = ask_file(|d| d.set_directory(io::home()).pick_folder()) {
            self.export_stems_to(dir);
        }
    }

    pub fn export_stems_to(&mut self, dir: PathBuf) {
        self.spawn("Exporting the instruments", move |s, prog, cancel| {
            let n = s.project.tracks.len().max(1);
            let mut saved = 0;
            for i in 0..s.project.tracks.len() {
                let mut p = (*s.project).clone();
                p.tracks.iter_mut().enumerate().for_each(|(k, t)| t.solo = k == i);
                p.groups.iter_mut().for_each(|g| g.solo = false);
                p.master_fx.clear();
                let name: String = tr(&p.tracks[i].name).chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
                let snap = Snapshot::new(p, s.bank.clone(), s.patches.clone()).with(&s.plugs);
                let Some(v) = render(snap, 44100.0, &AtomicU32::new(0), cancel) else { return Done::Err(tr("Export cancelled").into()) };
                if v.iter().any(|x| x.abs() > 1e-4) {
                    if let Err(e) = io::write_safe(&dir.join(format!("{:02} {name}.wav", i + 1)), &io::wav_bytes(&v, 44100)) {
                        return Done::Err(e);
                    }
                    saved += 1;
                }
                prog.store(((i + 1) * 1000 / n) as u32, Relaxed);
            }
            Done::Msg(t!("Exported files: {}. Folder: {}", saved, dir.display()))
        });
    }

    fn export_midi(&mut self) {
        if !self.has_music() {
            return;
        }
        let f = ask_file(|d| d.add_filter("MIDI", &["mid"]).set_file_name(format!("{}.mid", tr(&self.p.name))).save_file());
        if let Some(f) = f {
            match io::write_safe(&f, &io::midi_bytes(&self.p)) {
                Ok(()) => self.note(t!("Exported: {}", f.display()), false),
                Err(e) => self.note(e, true),
            }
        }
    }

    pub fn modal(&self) -> Frame {
        let th = self.th();
        Frame::new().fill(th.panel).corner_radius(12).inner_margin(20).stroke(Stroke::new(1.0, th.line)).shadow(Shadow { offset: [0, 16], blur: 48, spread: 0, color: Color32::from_black_alpha(120) })
    }

    pub fn dialogs(&mut self, ctx: &Context) {
        if let Some(j) = &self.job {
            match j.rx.try_recv() {
                Ok(d) => {
                    self.job = None;
                    match d {
                        Done::Msg(m) => self.note(m, false),
                        Done::Err(e) => self.note(e, true),
                        Done::Mix(v) => {
                            for (id, vol) in v {
                                if let Some(t) = self.p.tracks.iter_mut().find(|t| t.id == id) {
                                    t.vol = vol;
                                }
                            }
                            self.note(tr("Levels are set. Ctrl+Z restores the old ones"), false);
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.job = None;
                    self.note(tr("The task stopped unexpectedly. Try again"), true);
                }
                Err(_) => self.job_window(ctx),
            }
        }
        if self.credits {
            self.credits_window(ctx);
        }
        self.versions_window(ctx);
        if self.welcome {
            self.welcome_window(ctx);
        }
        self.files_window(ctx);
        self.naming_window(ctx);
        if self.rename.is_some() {
            self.rename_window(ctx);
        }
        if let Some(a) = self.ask {
            self.ask_window(ctx, a);
        }
    }

    fn job_window(&mut self, ctx: &Context) {
        let th = self.th();
        let Some(j) = &self.job else { return };
        Modal::new(Id::unique("job")).frame(self.modal()).show(ctx, |ui| {
            ui.set_width(360.0);
            title(ui, j.title, 16.0);
            let k = j.progress.load(Relaxed) as f32 / 1000.0;
            let (r, _) = ui.allocate_exact_size(vec2(360.0, 6.0), Sense::hover());
            ui.painter().rect_filled(r, 2, th.well);
            ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * k.min(1.0), r.height())), 2, th.text);
            ui.add_space(4.0);
            if btn(ui, &th, "Cancel", Look::Key).clicked() {
                j.cancel.store(true, Relaxed);
            }
        });
    }

    fn ask_window(&mut self, ctx: &Context, a: After) {
        let th = self.th();
        Modal::new(Id::unique("ask")).frame(self.modal()).show(ctx, |ui| {
            ui.set_width(400.0);
            title(ui, "Save changes?", 16.0);
            label(ui, &t!("{} has unsaved changes.", tr(&self.p.name)), 13.5, th.dim);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if btn(ui, &th, "Save", Look::Main).clicked() {
                    if self.path.is_none() {
                        // Имени ещё нет: спросим его и сразу продолжим.
                        self.ask = None;
                        self.ask_name(Some(a));
                    } else if self.save(false) {
                        self.ask = None;
                        self.go(a);
                    }
                }
                if btn(ui, &th, "Do not save", Look::Key).clicked() {
                    // Передумать можно и потом: копия остаётся в прежних версиях.
                    self.keep_copy();
                    self.ask = None;
                    self.go(a);
                }
                if btn(ui, &th, "Cancel", Look::Key).clicked() {
                    self.ask = None;
                }
            });
        });
    }

    fn rename_window(&mut self, ctx: &Context) {
        let th = self.th();
        let Some((what, mut text)) = self.rename.take() else { return };
        let mut done = false;
        let m = Modal::new(Id::unique("rename")).frame(self.modal()).show(ctx, |ui| {
            ui.set_width(320.0);
            title(ui, "Rename", 16.0);
            let r = ui.add(TextEdit::singleline(&mut text).char_limit(40).desired_width(f32::INFINITY));
            if !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            done = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            done |= btn(ui, &th, "Done", Look::Main).clicked();
        });
        if done {
            let t = text.trim();
            if !t.is_empty() {
                match what {
                    Named::Track(i) => self.p.tracks[i].name = t.into(),
                    Named::Part(i) => self.p.parts[i].name = t.into(),
                    Named::Group(i) => self.p.groups[i].name = t.into(),
                }
            }
        } else if !m.should_close() {
            self.rename = Some((what, text));
        }
    }

    /// Кто записал инструменты и на каких условиях. Лицензии требуют показать это в программе.
    fn credits_window(&mut self, ctx: &Context) {
        let th = self.th();
        let m = Modal::new(Id::unique("credits")).frame(self.modal()).show(ctx, |ui| {
            ui.set_width(620.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            title(ui, "About the sounds", 18.0);
            label(ui, "Real instruments recorded by these people. The recordings were trimmed, tuned and compressed for Taktonia", 13.0, th.dim);
            ui.add_space(8.0);
            ScrollArea::vertical().max_height(400.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for c in &catalog::CREDITS {
                    ui.label(RichText::new(c.what).font(font(13.5)).color(th.text));
                    ui.label(RichText::new(format!("{}. {}", c.who, c.licence)).font(font(12.5)).color(th.mute));
                    ui.add_space(8.0);
                }
                ui.label(RichText::new("MuseScore_General licence").font(font(13.5)).color(th.text));
                ui.label(RichText::new(catalog::MIT).font(font(11.5)).color(th.mute));
            });
            ui.add_space(8.0);
            if btn(ui, &th, "Done", Look::Main).clicked() {
                self.credits = false;
            }
        });
        if m.should_close() {
            self.credits = false;
        }
    }

    fn welcome_window(&mut self, ctx: &Context) {
        let th = self.th();
        let m = Modal::new(Id::unique("welcome")).frame(self.modal()).show(ctx, |ui| {
            const W: f32 = 232.0;
            ui.set_width(W * 3.0 + 16.0);
            // В низком окне строка недавних не помещается, они есть и в меню «Файл».
            let tall = ctx.content_rect().height();
            let first = self.intro.is_some();
            self.look_at_files(ctx);
            let recent = if tall > if first { 736.0 } else { 692.0 } { self.recent_files(3) } else { vec![] };
            if first {
                let room = tall - 530.0 - if recent.is_empty() { 0.0 } else { 76.0 };
                self.intro_card(ui, if room < 56.0 { 0.0 } else { room.min(168.0) });
                ui.add_space(16.0);
            }
            // Рядом с пьесой карточки ниже: описание в одну строку.
            let high = if first { 64.0 } else { 92.0 };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    title(ui, "New track", 18.0);
                    label(ui, "Each template is a finished track. Change anything in it", 13.5, th.dim);
                });
                ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                    let r = btn(ui, &th, &lang::now().name, Look::Menu);
                    hint(&r, "Language of the interface");
                    Popup::menu(&r).show(|ui| {
                        ui.set_width(180.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        self.lang_rows(ui);
                    });
                });
            });
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (row, line) in styles::cards().chunks(3).enumerate() {
                ui.horizontal(|ui| {
                    for (k, s) in line.iter().enumerate() {
                        let i = row * 3 + k;
                        let (r, resp) = ui.allocate_exact_size(vec2(W, high), Sense::click());
                        let hot = resp.hovered() || resp.has_focus();
                        let p = ui.painter();
                        p.rect(r, 6, if hot { th.key } else { th.card }, Stroke::new(1.0, if hot { mix(th.key, th.text, 0.16) } else { th.line }), StrokeKind::Inside);
                        p.text(r.left_top() + vec2(12.0, 18.0), Align2::LEFT_CENTER, tr(s.name), font(15.0), th.text);
                        p.text(r.right_top() + vec2(-12.0, 18.0), Align2::RIGHT_CENTER, format!("{:.0}", s.bpm), font(12.5), th.mute);
                        if first {
                            p.text(r.left_top() + vec2(12.0, 37.0), Align2::LEFT_CENTER, fit(p, tr(s.about), font(12.5), W - 24.0), font(12.5), th.dim);
                            hint(&resp, s.about);
                        } else {
                            let g = p.layout(tr(s.about).into(), font(12.5), th.dim, W - 24.0);
                            p.galley(r.left_top() + vec2(12.0, 32.0), g, th.dim);
                        }
                        // Рисунок бочки этого стиля: шестнадцать клеток такта.
                        for (q, on_) in s.cells.iter().enumerate() {
                            let b = Rect::from_min_size(r.left_bottom() + vec2(12.0 + q as f32 * 13.0, if first { -13.0 } else { -20.0 }), vec2(11.0, if first { 4.0 } else { 8.0 }));
                            p.rect_filled(b, 1, if *on_ { col(0) } else if hot { th.card } else { th.key });
                        }
                        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, s.name));
                        mark(ui.ctx(), s.name, r);
                        if resp.clicked() {
                            self.acts.push(Act::Load(Box::new(styles::template(i)), None));
                        }
                    }
                });
            }
            if !recent.is_empty() {
                ui.add_space(4.0);
                label(ui, "Recent projects", 13.5, th.dim);
                ui.horizontal(|ui| {
                    for (k, (path, name, when)) in recent.into_iter().enumerate() {
                        if self.file_row(ui, W, &path, &name, &when, &format!("recent {k}")) {
                            self.open_path(&path);
                        }
                    }
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if btn(ui, &th, "Empty track", Look::Main).clicked() {
                    self.acts.push(Act::Load(Box::new(styles::blank()), None));
                }
                if btn(ui, &th, "Open project", Look::Key).clicked() {
                    self.show_files();
                }
                let last = Self::autosave_path();
                if last.exists() && btn(ui, &th, "Restore last session", Look::Key).clicked() {
                    self.open_path(&last);
                }
            });
        });
        if m.should_close() {
            (self.welcome, self.intro) = (false, None);
        }
    }

    pub fn help_panel(&mut self, ui: &mut Ui) {
        let th = self.th();
        ScrollArea::vertical().id_salt("help").auto_shrink([false, false]).show(ui, |ui| {
            title(ui, "First steps", 15.0);
            ui.add_space(4.0);
            let mut steps = [
                ("Press Space", "The pattern plays in a loop"),
                ("Make a beat", "Beat tab: click the cells"),
                ("Draw a melody", "Piano roll tab: click the grid, or press Hum a melody and sing it"),
                ("Build the track", "Arrange tab for the order of patterns, Mixer for effects"),
                ("Export", "File, then Export track to MP3"),
            ];
            if self.set.advanced {
                // В Advanced вкладок нет, те же шаги делаются в окнах.
                steps[1].1 = "Channel rack, F6: click the cells";
                steps[2].1 = "Piano roll, F7: click the grid, or press Hum a melody and sing it";
                steps[3].1 = "Playlist, F5, for the order of patterns, Mixer, F9, for effects";
            }
            for (i, (a, b)) in steps.iter().enumerate() {
                let ok = self.done[i];
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    let c = r.center();
                    if ok {
                        ui.painter().line(vec![c + vec2(-5.0, 0.0), c + vec2(-1.5, 4.0), c + vec2(5.5, -4.5)], Stroke::new(1.5, th.good));
                    } else {
                        ui.painter().text(c, Align2::CENTER_CENTER, i + 1, font(13.5), th.mute);
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        label(ui, a, 13.5, if ok { th.dim } else { th.text });
                        label(ui, b, 12.5, th.mute);
                    });
                });
            }
            ui.add_space(16.0);
            title(ui, "Keyboard", 15.0);
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let pages: &[(&str, &str)] = if self.set.advanced {
                &[
                    ("F5", "Playlist"),
                    ("F6", "Channel rack"),
                    ("F7", "Piano roll"),
                    ("F8", "Browser"),
                    ("F9", "Mixer"),
                    ("+   -", "Switch patterns"),
                    ("Ctrl+Q", "Quantize"),
                    ("Ctrl+L", "Legato"),
                    ("Ctrl+U", "Chop into steps"),
                    ("Ctrl+G", "Glue together"),
                    ("Alt+S", "Strum"),
                    ("Alt+A", "Arpeggiate"),
                    ("Alt+H", "Humanize"),
                    ("Alt+R", "Random velocity"),
                    ("Alt+M", "Mute or unmute"),
                    ("Alt+Y", "Flip upside down"),
                ]
            } else {
                &[("F1 – F5", "Switch tabs")]
            };
            let notes = [
                ("Ctrl+R", "Repeat to the end"),
                ("Shift+arrows", "Octave, note length"),
                ("Ctrl+wheel", "Zoom the timeline"),
                ("Drag along the ruler", "Repeat a piece of the track"),
            ];
            for (k, t) in pages.iter().copied().chain([
                ("Space", "Play, stop"),
                ("Z – M, Q – P", "Play notes"),
                ("[   ]", "Octave down, up"),
                ("Ctrl+Z, Ctrl+Y", "Undo, redo"),
                ("Ctrl+S", "Save"),
                ("Ctrl+Shift+B", "Bring back what I played"),
                ("Left drag", "Paint notes"),
                ("Right drag", "Select notes"),
                ("Ctrl+C, V, D", "Copy, paste, duplicate notes"),
                ("Alt+G", "Slide into the selected note"),
                ("Arrows", "Move selected notes"),
                notes[0],
                notes[1],
                notes[2],
                ("K", "Knife in Arrange"),
                ("Ctrl and + or -", "Interface size"),
                ("Right click", "Delete, or open a menu"),
            ]) {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                let p = ui.painter();
                p.text(r.left_center(), Align2::LEFT_CENTER, fit(p, tr(k), font(12.5), 108.0), font(12.5), th.text);
                // Длинная подпись набирается мельче, а не обрывается.
                let long = p.layout_no_wrap(tr(t).into(), font(12.5), th.dim).size().x > r.width() - 114.0;
                let f = font(if long { 11.0 } else { 12.5 });
                p.text(r.left_center() + vec2(114.0, 0.0), Align2::LEFT_CENTER, fit(p, tr(t), f.clone(), r.width() - 114.0), f, th.dim);
                p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, alpha(th.line, 0.6)));
            }
            ui.add_space(12.0);
            label(ui, "Sounds and MIDI files can be dropped onto the window", 12.5, th.mute);
        });
    }
}