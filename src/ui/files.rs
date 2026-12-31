//! Проекты под рукой: последние с картинкой и датой, поиск по всем и сохранение без хождения по папкам.
use super::intro::{Intro, stem};
use super::*;

/// Картинка проекта: все его ноты в маленьком прямоугольнике, координаты от 0 до 1.
pub struct Mini {
    lines: Vec<(f32, f32, f32, usize)>,
    secs: f32,
    bpm: f32,
}

/// Больше чёрточек на такой картинке не разглядеть.
const LINES: usize = 420;
/// Дальше список незачем листать, есть поиск.
const MOST: usize = 300;
/// Файл тяжелее читается заметно долго, он обходится без картинки.
const HEAVY: u64 = 48 << 20;

impl Mini {
    fn of(p: &Project) -> Self {
        let mut x = Intro::of(p, String::new(), "", false);
        if x.dashes.is_empty() {
            // Песни ещё нет: рисуем первый паттерн с нотами.
            if let Some(i) = p.parts.iter().position(|q| q.notes.values().any(|n| !n.is_empty())) {
                let mut q = p.clone();
                q.parts[i].clips = vec![Clip { bar: 0, len: q.parts[i].bars.max(1), off: 0 }];
                x = Intro::of(&q, String::new(), "", false);
            }
        }
        let low = x.keys.0 as f32;
        let high = (x.keys.1 as f32).max(low + 12.0);
        let secs = x.secs.max(0.1);
        let step = x.dashes.len().div_ceil(LINES).max(1);
        let line = |d: &intro::Dash| ((d.from / secs).clamp(0.0, 1.0), (d.to / secs).clamp(0.0, 1.0), ((d.key as f32 - low) / (high - low)).clamp(0.0, 1.0), d.color);
        Self { lines: x.dashes.iter().step_by(step).map(line).collect(), secs: if p.song_bars() == 0 { 0.0 } else { x.secs }, bpm: p.bpm }
    }

    fn draw(&self, p: &Painter, th: &Th, r: Rect) {
        let r = r.shrink2(vec2(5.0, 6.0));
        for (a, b, k, c) in &self.lines {
            let x = r.left() + a * r.width();
            let y = r.bottom() - k * r.height();
            let w = ((b - a) * r.width()).max(1.0);
            p.rect_filled(Rect::from_min_size(pos2(x, y - 1.0), vec2(w, 2.0)), 0, mix(th.well, col(*c), 0.85));
        }
    }
}

enum Word {
    List(Vec<(PathBuf, u64)>),
    Pic(PathBuf, u64, Option<Mini>),
}

#[derive(Default)]
pub struct Shelf {
    pub open: bool,
    /// Окно только что открыли: курсор сразу в поиске.
    fresh: bool,
    find: String,
    by_name: bool,
    /// Файлы на диске, свежие первыми.
    files: Vec<(PathBuf, u64)>,
    /// Картинки и время файла, с которого они сняты. Пустая значит, что файл не читается.
    pics: HashMap<PathBuf, (u64, Option<Mini>)>,
    rx: Option<Receiver<Word>>,
    seen: Option<Instant>,
}

/// Окно «Сохранить трек».
pub struct Naming {
    name: String,
    dir: PathBuf,
    /// Что сделать, когда трек сохранится.
    then: Option<After>,
    fresh: bool,
}

/// Проекты в этих папках, свежие первыми.
pub fn gather(dirs: &[PathBuf], skip: &Path) -> Vec<(PathBuf, u64)> {
    let mut v: Vec<(PathBuf, u64)> = vec![];
    let mut known = std::collections::HashSet::new();
    for e in dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
        let p = e.path();
        if p == skip || !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("takt")) || !p.is_file() {
            continue;
        }
        if let Some(at) = io::saved_at(&p).filter(|_| known.insert(p.to_string_lossy().to_lowercase())) {
            v.push((p, at));
        }
    }
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(MOST);
    v
}

/// Имя, которое примет Windows.
fn file_name(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    s.trim().trim_end_matches('.').trim_end().to_string()
}

/// Свободное имя: «Трек», «Трек 2», «Трек 3».
fn free_name(dir: &Path, name: &str) -> String {
    let name = file_name(name);
    let name = if name.is_empty() { "Taktonia".to_string() } else { name };
    // У «Трек 2» следующая копия «Трек 3», а не «Трек 2 2».
    let (base, from) = match name.rsplit_once(' ').and_then(|(a, n)| Some((a.to_string(), n.parse::<u32>().ok().filter(|n| (2..1000).contains(n))?))) {
        Some((a, n)) => (a, n + 1),
        None => (name.clone(), 2),
    };
    if !dir.join(format!("{name}.takt")).exists() {
        return name;
    }
    (from..).map(|n| format!("{base} {n}")).find(|n| !dir.join(format!("{n}.takt")).exists()).unwrap_or(name)
}

fn show_in_folder(path: &Path) {
    if crate::quiet() {
        return println!("показать в папке: {}", path.display());
    }
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

impl App {
    pub fn show_files(&mut self) {
        (self.shelf.open, self.shelf.fresh) = (true, true);
        self.shelf.find.clear();
    }

    /// Просматривает папки с проектами в отдельном потоке, пока список на экране.
    pub fn look_at_files(&mut self, ctx: &Context) {
        loop {
            match self.shelf.rx.as_ref().map(|r| r.try_recv()) {
                Some(Ok(Word::List(v))) => self.shelf.files = v,
                Some(Ok(Word::Pic(p, at, m))) => {
                    self.shelf.pics.insert(p, (at, m));
                }
                Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                    self.shelf.rx = None;
                    self.shelf.seen = Some(Instant::now());
                }
                _ => break,
            }
        }
        if self.frozen() || self.shelf.rx.is_some() || self.shelf.seen.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
            return;
        }
        let mut dirs = vec![io::home()];
        dirs.extend(self.set.save_dir.iter().cloned());
        dirs.extend(self.set.recent.iter().filter_map(|p| p.parent()).map(Path::to_path_buf));
        let known: HashMap<PathBuf, u64> = self.shelf.pics.iter().map(|(p, x)| (p.clone(), x.0)).collect();
        let (tx, rx) = channel();
        self.shelf.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // Человек мог разложить треки по папкам внутри папки программы.
            let inner = std::fs::read_dir(io::home()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir() && *p != io::versions_dir());
            dirs.extend(inner.collect::<Vec<_>>());
            let v = gather(&dirs, &App::autosave_path());
            if tx.send(Word::List(v.clone())).is_err() {
                return;
            }
            ctx.request_repaint();
            for (p, at) in v {
                if known.get(&p) == Some(&at) {
                    continue;
                }
                let light = std::fs::metadata(&p).is_ok_and(|m| m.len() < HEAVY);
                let m = if light { io::load_project(&p).ok().map(|x| Mini::of(&x)) } else { None };
                if tx.send(Word::Pic(p, at, m)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }

    /// Последние проекты: сначала те, что открывали, потом остальные с диска.
    pub fn recent_files(&self, most: usize) -> Vec<(PathBuf, String, String)> {
        let mut v = self.recent(most);
        let now = io::now_secs();
        for (p, at) in &self.shelf.files {
            if v.len() >= most {
                break;
            }
            if !v.iter().any(|x| x.0 == *p) {
                v.push((p.clone(), stem(p), ago(now.saturating_sub(*at))));
            }
        }
        v
    }

    fn picture(&self, p: &Painter, r: Rect, path: &Path) {
        let th = self.th();
        p.rect(r, 4, th.well, Stroke::new(1.0, th.line), StrokeKind::Inside);
        if let Some((_, Some(m))) = self.shelf.pics.get(path) {
            m.draw(&p.with_clip_rect(r), &th, r);
        }
    }

    /// Строка с картинкой, именем и датой.
    pub fn file_row(&self, ui: &mut Ui, w: f32, path: &Path, name: &str, when: &str, id: &str) -> bool {
        let th = self.th();
        let (r, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::click());
        let hot = resp.hovered() || resp.has_focus();
        let p = ui.painter();
        p.rect(r, 6, if hot { th.key } else { th.card }, Stroke::new(1.0, if hot { mix(th.key, th.text, 0.16) } else { th.line }), StrokeKind::Inside);
        self.picture(p, Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(72.0, 36.0)), path);
        let x = r.left() + 86.0;
        p.text(pos2(x, r.top() + 15.0), Align2::LEFT_CENTER, fit(p, name, font(13.5), r.right() - x - 8.0), font(13.5), th.text);
        p.text(pos2(x, r.top() + 31.0), Align2::LEFT_CENTER, when, font(12.0), th.mute);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        mark(ui.ctx(), id, r);
        hint(&resp, path.display().to_string());
        resp.clicked()
    }

    /// Правая половина меню «Файл».
    pub fn file_recent(&mut self, ui: &mut Ui) {
        menu_head(ui, &self.th(), "Recent projects");
        ui.spacing_mut().item_spacing.y = 4.0;
        let list = self.recent_files(6);
        if list.is_empty() {
            label(ui, "No projects yet. Save a track and it will appear here", 13.0, self.th().mute);
        }
        for (k, (path, name, when)) in list.into_iter().enumerate() {
            if self.file_row(ui, ui.available_width(), &path, &name, &when, &format!("recent {k}")) {
                self.pending = Some(path);
                self.guard(After::File);
                ui.close();
            }
        }
        ui.add_space(4.0);
        if btn(ui, &self.th(), "All projects", Look::Key).clicked() {
            self.show_files();
            ui.close();
        }
    }

    pub fn files_window(&mut self, ctx: &Context) {
        if !self.shelf.open {
            return;
        }
        self.look_at_files(ctx);
        let th = self.th();
        let (mut pick, mut disk) = (None, false);
        let high = (ctx.content_rect().height() - 230.0).clamp(200.0, 470.0);
        let m = Modal::new(Id::unique("files")).frame(self.modal()).show(ctx, |ui| {
            const W: f32 = 232.0;
            const H: f32 = 116.0;
            ui.set_width(W * 3.0 + 16.0 + 12.0);
            title(ui, "Projects", 18.0);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let e = ui.add(TextEdit::singleline(&mut self.shelf.find).hint_text(tr("Search projects")).font(font(13.5)).desired_width(280.0));
                if std::mem::take(&mut self.shelf.fresh) {
                    e.request_focus();
                }
                let by = [("By date", "The newest first"), ("By name", "In alphabetical order")];
                if let Some(k) = seg(ui, &th, self.shelf.by_name as usize, &by) {
                    self.shelf.by_name = k == 1;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let r = btn(ui, &th, "Find on disk", Look::Key);
                    hint(&r, "Opens a project from any other folder. After that its folder is listed here too");
                    disk = r.clicked();
                });
            });
            ui.add_space(8.0);
            let need = self.shelf.find.trim().to_lowercase();
            let mut list: Vec<(PathBuf, u64, String)> = self.shelf.files.iter().map(|(p, at)| (p.clone(), *at, stem(p))).filter(|x| x.2.to_lowercase().contains(&need)).collect();
            if self.shelf.by_name {
                list.sort_by_key(|x| x.2.to_lowercase());
            }
            if !need.is_empty() && ui.input(|i| i.key_pressed(Key::Enter)) {
                pick = list.first().map(|x| x.0.clone());
            }
            ScrollArea::vertical().id_salt("files").max_height(high).min_scrolled_height(high).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                if list.is_empty() {
                    let text = if self.shelf.rx.is_some() {
                        "Looking for projects"
                    } else if need.is_empty() {
                        "No projects yet. Save a track and it will appear here"
                    } else {
                        "Nothing found"
                    };
                    label(ui, text, 13.5, th.mute);
                }
                let now = io::now_secs();
                for line in list.chunks(3) {
                    ui.horizontal(|ui| {
                        for (path, at, name) in line {
                            let (r, resp) = ui.allocate_exact_size(vec2(W, H), Sense::click());
                            if !ui.is_rect_visible(r) {
                                continue;
                            }
                            let hot = resp.hovered() || resp.has_focus();
                            let p = ui.painter();
                            p.rect(r, 6, if hot { th.key } else { th.card }, Stroke::new(1.0, if hot { mix(th.key, th.text, 0.16) } else { th.line }), StrokeKind::Inside);
                            self.picture(p, Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(W - 12.0, 64.0)), path);
                            let mut right = r.right() - 10.0;
                            if self.path.as_ref() == Some(path) {
                                p.rect_filled(Rect::from_center_size(pos2(right - 2.0, r.top() + 84.0), vec2(4.0, 10.0)), 1, th.lamp);
                                right -= 12.0;
                            }
                            p.text(r.left_top() + vec2(10.0, 84.0), Align2::LEFT_CENTER, fit(p, name, font(14.0), right - r.left() - 14.0), font(14.0), th.text);
                            p.text(r.left_top() + vec2(10.0, 102.0), Align2::LEFT_CENTER, ago(now.saturating_sub(*at)), font(12.0), th.mute);
                            let about = match self.shelf.pics.get(path) {
                                Some((_, Some(m))) if m.secs > 0.0 => format!("{}  {:.0} BPM", intro::clock_text(m.secs), m.bpm),
                                Some((_, Some(m))) => format!("{:.0} BPM", m.bpm),
                                _ => String::new(),
                            };
                            p.text(r.right_top() + vec2(-10.0, 102.0), Align2::RIGHT_CENTER, about, font(12.0), th.mute);
                            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
                            mark(ui.ctx(), name, r);
                            hint(&resp, path.display().to_string());
                            if resp.clicked() {
                                pick = Some(path.clone());
                            }
                            resp.context_menu(|ui| {
                                ui.set_width(240.0);
                                if item(ui, "Show in folder") {
                                    show_in_folder(path);
                                    ui.close();
                                }
                                if item(ui, "Make a copy") {
                                    self.copy_file(path);
                                    ui.close();
                                }
                                if item(ui, "Start Taktonia with this") {
                                    self.set.start_file = Some(path.clone());
                                    self.set.start = "file".into();
                                    self.save_settings();
                                    self.note(tr("Taktonia will open with this next time"), false);
                                    ui.close();
                                }
                            });
                        }
                    });
                }
            });
        });
        if m.should_close() {
            self.shelf.open = false;
        }
        if let Some(p) = pick {
            self.shelf.open = false;
            self.pending = Some(p);
            self.guard(After::File);
        } else if disk {
            self.shelf.open = false;
            self.guard(After::Open);
        }
    }

    fn copy_file(&mut self, path: &Path) {
        let Some(dir) = path.parent() else { return };
        let to = dir.join(format!("{}.takt", free_name(dir, &stem(path))));
        // Windows оставляет копии старую дату, а в списке она должна быть первой.
        let fresh = |_| std::fs::File::options().write(true).open(&to)?.set_modified(std::time::SystemTime::now());
        match std::fs::copy(path, &to).and_then(fresh) {
            Ok(_) => {
                self.note(t!("Saved: {}", to.display()), false);
                self.shelf.seen = None;
            }
            Err(e) => self.note(t!("Could not write {}: {}", to.display(), e), true),
        }
    }

    /// Спрашивает только имя. Папка уже выбрана: та же, что в прошлый раз.
    pub fn ask_name(&mut self, then: Option<After>) {
        let own = self.path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf);
        let dir = own.or_else(|| self.set.save_dir.clone().filter(|d| d.is_dir())).unwrap_or_else(io::home);
        self.naming = Some(Naming { name: free_name(&dir, tr(&self.p.name)), dir, then, fresh: true });
    }

    pub fn naming_window(&mut self, ctx: &Context) {
        let th = self.th();
        let Some(mut n) = self.naming.take() else { return };
        let (mut done, mut stop) = (false, false);
        let mut to = None;
        let m = Modal::new(Id::unique("naming")).frame(self.modal()).show(ctx, |ui| {
            ui.set_width(420.0);
            title(ui, "Save track", 16.0);
            let id = Id::unique("naming text");
            let r = ui.add(TextEdit::singleline(&mut n.name).id(id).char_limit(60).font(font(15.0)).desired_width(f32::INFINITY));
            if std::mem::take(&mut n.fresh) {
                r.request_focus();
                select_all(ui, id, &n.name);
            }
            let name = file_name(&n.name);
            let path = n.dir.join(format!("{name}.takt"));
            let taken = !name.is_empty() && path.exists() && self.path.as_ref() != Some(&path);
            if !name.is_empty() && !taken {
                to = Some(path);
            }
            ui.horizontal(|ui| {
                // Хватает двух последних папок, полный путь под мышью.
                let parts: Vec<_> = n.dir.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
                let g = fit(ui.painter(), &parts[parts.len().saturating_sub(2)..].join("\\"), font(12.5), 270.0);
                hint(&ui.label(RichText::new(g).font(font(12.5)).color(th.mute)), n.dir.display().to_string());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if btn(ui, &th, "Another folder", Look::Key).clicked() {
                        if let Some(d) = ask_file(|d| d.set_directory(&n.dir).pick_folder()) {
                            n.dir = d;
                        }
                    }
                });
            });
            if taken {
                label(ui, "This folder already has a track with this name", 12.5, th.bad);
            }
            ui.add_space(8.0);
            done = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.horizontal(|ui| {
                ui.add_enabled_ui(to.is_some(), |ui| done |= btn(ui, &th, "Save", Look::Main).clicked());
                stop = btn(ui, &th, "Cancel", Look::Key).clicked();
            });
        });
        if let (true, Some(path)) = (done, &to) {
            if self.save_to(path) {
                self.set.save_dir = Some(n.dir);
                self.save_settings();
                self.shelf.seen = None;
                if let Some(a) = n.then {
                    self.go(a);
                }
                return;
            }
        } else if done {
            n.fresh = true;
        }
        if !(stop || m.should_close()) {
            self.naming = Some(n);
        }
    }
}

pub fn tests() -> Vec<(bool, String)> {
    let mut v = vec![];
    let dir = std::env::temp_dir().join(format!("taktonia-files-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let song = styles::start("");
    let mut loose = styles::blank();
    let id = loose.tracks[6].id;
    loose.parts[0].notes.insert(id, vec![Note { t: 0, len: STEP, key: 60, vel: 1.0, ..Note::default() }]);
    let saved = io::save_project(&song, &dir.join("Ночь.takt")).is_ok() && io::save_project(&loose, &dir.join("Набросок.takt")).is_ok();
    let _ = std::fs::write(dir.join("Мусор.takt"), "не проект");
    let _ = std::fs::write(dir.join("Картинка.png"), "не проект");
    let _ = std::fs::write(dir.join("last session.takt"), "{}");
    let list = gather(&[dir.clone(), dir.clone()], &dir.join("last session.takt"));
    v.push((saved && list.len() == 3 && list.windows(2).all(|w| w[0].1 >= w[1].1), format!("Список проектов: {} из 3, без повторов и чужих файлов", list.len())));
    let (a, b) = (Mini::of(&song), Mini::of(&loose));
    let inside = |m: &Mini| m.lines.iter().all(|l| (0.0..=1.0).contains(&l.0) && l.1 >= l.0 && l.1 <= 1.0 && (0.0..=1.0).contains(&l.2));
    v.push((a.lines.len() > 100 && a.lines.len() <= LINES && a.secs > 60.0 && inside(&a), format!("Картинка трека: {} чёрточек", a.lines.len())));
    v.push((b.lines.len() == 1 && b.secs == 0.0 && inside(&b) && Mini::of(&styles::blank()).lines.is_empty(), "Картинка наброска без песни".into()));
    let names = [free_name(&dir, "Ночь"), free_name(&dir, "Утро"), free_name(&dir, "a/b: c?"), free_name(&dir, " .. ")];
    let _ = std::fs::copy(dir.join("Ночь.takt"), dir.join("Ночь 2.takt"));
    let next = [free_name(&dir, "Ночь"), free_name(&dir, "Ночь 2")];
    v.push((names == ["Ночь 2", "Утро", "a_b_ c_", "Taktonia"] && next == ["Ночь 3", "Ночь 3"], format!("Свободные имена файлов: {names:?} {next:?}")));
    let _ = std::fs::remove_dir_all(&dir);
    v
}
