//! Самопроверка интерфейса: `taktonia --drive сценарий.txt`.
//! Сценарий сам щёлкает мышью и делает снимки окна. Файлы пользователя не трогает.
use super::*;
use std::sync::atomic::AtomicUsize;

pub struct Drive {
    lines: std::collections::VecDeque<Vec<String>>,
    wait: u32,
    /// До какого времени ничего не делать: `secs 2.5`.
    until: Option<Instant>,
    shots: Arc<AtomicUsize>,
    queue: std::collections::VecDeque<Event>,
}

impl Drive {
    pub fn load(p: &Path) -> Option<Self> {
        let t = std::fs::read_to_string(p).ok()?;
        let lines = t.lines().map(|l| l.split_whitespace().map(String::from).collect::<Vec<_>>()).filter(|v| !v.is_empty()).collect();
        Some(Self { lines, wait: 20, until: None, shots: Arc::new(AtomicUsize::new(0)), queue: Default::default() })
    }

    fn click(&mut self, at: Pos2, to: Option<Pos2>, button: PointerButton, modifiers: Modifiers) {
        let b = |pos, pressed| Event::PointerButton { pos, button, pressed, modifiers };
        self.queue.push_back(Event::ModifiersChanged(modifiers));
        self.queue.push_back(Event::PointerMoved(at));
        self.queue.push_back(b(at, true));
        if let Some(q) = to {
            for i in 1..=8 {
                self.queue.push_back(Event::PointerMoved(at + (q - at) * (i as f32 / 8.0)));
            }
        }
        self.queue.push_back(b(to.unwrap_or(at), false));
        self.queue.push_back(Event::ModifiersChanged(Modifiers::NONE));
    }

    pub fn step(&mut self, app: &mut App, ctx: &Context, raw: &mut RawInput) {
        // Настоящая мышь не должна мешать сценарию.
        raw.events.retain(|e| !matches!(e, Event::PointerMoved(_) | Event::PointerButton { .. } | Event::PointerGone | Event::Key { .. } | Event::MouseWheel { .. } | Event::ModifiersChanged(_)));
        raw.focused = true;
        if self.shots.load(Relaxed) > 0 {
            return;
        }
        if let Some(e) = self.queue.pop_front() {
            raw.events.push(e);
            return;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        if self.until.is_some_and(|t| t > Instant::now()) {
            return;
        }
        let Some(l) = self.lines.pop_front() else {
            app.force_exit = true;
            return;
        };
        let n = |i: usize| l.get(i).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
        self.wait = 3;
        match l[0].as_str() {
            "click" => self.click(pos2(n(1), n(2)), None, PointerButton::Primary, Modifiers::NONE),
            // Нажать кнопку по её имени: `press Auto mix`.
            "press" | "menu" => {
                let name = l[1..].join(" ");
                let marks: std::collections::HashMap<String, Rect> = ctx.data(|d| d.get_temp(Id::unique("marks"))).unwrap_or_default();
                match marks.get(&name) {
                    Some(r) => self.click(r.center(), None, if l[0] == "press" { PointerButton::Primary } else { PointerButton::Secondary }, Modifiers::NONE),
                    None => println!("ОШИБКА: на экране нет «{name}»"),
                }
                self.wait = 6;
            }
            "lang" => app.set_lang(l.get(1).map_or("en", String::as_str)),
            "missed" => println!("без перевода: {:?}", lang::missed()),
            "right" => self.click(pos2(n(1), n(2)), None, PointerButton::Secondary, Modifiers::NONE),
            "drag" => self.click(pos2(n(1), n(2)), Some(pos2(n(3), n(4))), PointerButton::Primary, Modifiers::NONE),
            "frame" => self.click(pos2(n(1), n(2)), Some(pos2(n(3), n(4))), PointerButton::Primary, Modifiers::SHIFT),
            "ctrl" => self.click(pos2(n(1), n(2)), Some(pos2(n(3), n(4))), PointerButton::Primary, Modifiers::COMMAND),
            "wipe" => self.click(pos2(n(1), n(2)), Some(pos2(n(3), n(4))), PointerButton::Secondary, Modifiers::NONE),
            // Протяжка без отпускания, чтобы снять экран посреди жеста, и само отпускание.
            "hold" => {
                self.click(pos2(n(1), n(2)), Some(pos2(n(3), n(4))), PointerButton::Primary, Modifiers::NONE);
                self.queue.truncate(self.queue.len() - 2);
            }
            "drop-at" => self.queue.push_back(Event::PointerButton { pos: pos2(n(1), n(2)), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }),
            // Блоки всех паттернов на дорожке.
            "blocks" => {
                let list: Vec<String> = app.p.parts.iter().map(|x| format!("{}[{}]", x.name, x.clips.iter().map(|c| format!("{}+{}", c.bar, c.len)).collect::<Vec<_>>().join(" "))).collect();
                println!("{}: выделено {}, {}", l[1..].join(" "), app.song.sel.len() + app.song.cuts.len(), list.join(" "));
                let clock = Clock::new(&app.p);
                for t in app.p.tracks.iter().filter(|t| !t.cuts.is_empty()) {
                    let v: Vec<String> = t
                        .cuts
                        .iter()
                        .map(|c| format!("{}..{:.0} из {:.2}+{:.2} скорость {:.2} высота {} громкость {} края {:.2}/{:.2}", c.t, c.end(&clock), c.from, c.secs, c.speed(&clock), c.pitch, c.db, c.fade[0], c.fade[1]))
                        .collect();
                    println!("  {}: {}", t.name, v.join(" | "));
                }
            }
            // Ctrl и колесо над точкой: `zoom x y 0.5`.
            "zoom" => {
                self.queue.push_back(Event::PointerMoved(pos2(n(1), n(2))));
                self.queue.push_back(Event::Zoom(n(3)));
            }
            // Ноты выбранной дорожки: начало и длина в шестнадцатых, клавиша.
            "notes" => {
                let mut v = app.cur_notes().cloned().unwrap_or_default();
                v.sort_by_key(|x| (x.t, x.key));
                let x = &app.p.parts[app.part];
                let list: Vec<String> = v.iter().take(40).map(|q| format!("{}+{}:{}", q.t as f32 / 24.0, q.len as f32 / 24.0, q.key)).collect();
                let clips: Vec<String> = x.clips.iter().map(|c| format!("{}+{}", c.bar, c.len)).collect();
                println!("{}: тактов {}, выделено {}, блоки [{}], нот {}: {}", l[1..].join(" "), x.bars, app.roll.selected.len(), clips.join(" "), v.len(), list.join(" "));
            }
            // Голос без микрофона: `take частота секунды`, с `again` ещё один дубль на раскрытую дорожку.
            "take" => {
                let wave = |i: usize| {
                    let x = i as f32 / 48000.0;
                    (x * n(1) * std::f32::consts::TAU).sin() * 0.5 * (0.2 + 0.8 * (x * 2.2).sin().abs())
                };
                let v: Vec<f32> = (0..(n(2) * 48000.0) as usize).map(wave).collect();
                let into = l.get(3).and(app.song.unfold);
                app.keep_voice(crate::voice::Sample::new(48000.0, v.clone(), v), app.cursor as u32, into);
            }
            // Напетая мелодия без микрофона: `hum сдвиг` в полутонах. С `voice` она ложится записью в трек.
            "hum" => {
                let beat = 60.0 / app.p.bpm;
                let tune = [(0, 57), (1, 60), (2, 64), (3, 62), (4, 60), (5, 59), (6, 57), (7, 57)];
                // `hum 0 voice 40` поёт её сорок раз подряд.
                let list: Vec<(f32, f32, f32)> = (0..n(3).max(1.0) as u32).flat_map(|k| tune.map(|(t, key)| ((k * 8 + t) as f32 * beat, beat - 0.05, key as f32 + n(1)))).collect();
                let v = crate::hum::sing(&list, 48000.0, 20.0, 0.2, 0.001);
                let s = crate::voice::Sample::new(48000.0, v.clone(), v);
                if l.get(2).is_some() { app.keep_voice(s, app.cursor as u32, None) } else { app.keep_hum(&s, 0.0) }
            }
            // Настройки микрофона: `mic метка`.
            "mic" => println!("{}: отсчёт {:.2}, запись {}, задержки {:?}, метроном {}", l[1..].join(" "), app.counting(), app.mic.is_some(), app.lags(), app.metronome),
            // Аккорды и дубли: `chords метка`.
            "chords" => {
                let list: Vec<String> = app.p.chords.iter().map(|c| format!("{}:{}+{}", c.name(), c.t as f32 / app.p.bar() as f32, c.len as f32 / app.p.bar() as f32)).collect();
                let own: Vec<&str> = app.p.tracks.iter().filter(|t| t.follow).map(|t| t.name.as_str()).collect();
                println!("{}: аккорды {list:?}, следуют {own:?}", l[1..].join(" "));
                for t in app.p.tracks.iter().filter(|t| !t.takes.is_empty()) {
                    println!("  {} ({}): дубли {:?}", t.name, t.inst.sample, t.takes.iter().map(|x| format!("{}: {:.2}+{:.2}", x.t, x.from, x.secs)).collect::<Vec<_>>());
                }
            }
            // Кусок для повтора: `zone метка`.
            "zone" => println!("{}: кусок {:?}, курсор {}, позиция {:.0}, играет {}", l[1..].join(" "), app.p.zone.map(|z| (z.t, z.end, z.on)), app.cursor, app.pos(), app.playing()),
            // Группы пульта и эффекты на всех полосах.
            "desk" => {
                let fx = |v: &[Effect]| v.iter().map(|f| f.title().to_string()).collect::<Vec<_>>().join("+");
                println!("{}: выбрано {:?}", l[1..].join(" "), app.strip);
                for (i, g) in app.p.groups.iter().enumerate() {
                    println!("  {}: дорожки {:?}, громкость {:.3}, M {}, S {}, эффекты [{}]", g.name, app.members(i), g.vol, g.mute, g.solo, fx(&g.fx));
                }
                println!("  эффекты дорожек: {}", app.p.tracks.iter().map(|t| format!("[{}]", fx(&t.fx))).collect::<Vec<_>>().join(" "));
            }
            // Что заморожено. `frost wait` ждёт, пока всё посчитается, `frost hot` изображает нехватку процессора.
            "frost" => match l.get(1).map(String::as_str) {
                Some("wait") if app.freezing() => {
                    self.lines.push_front(l);
                    return;
                }
                Some("wait") => {}
                Some("hot") => app.frost.hot = Instant::now().checked_sub(Duration::from_secs(5)),
                name => println!("{}: {}", name.unwrap_or(""), app.frost_log()),
            },
            "move" => self.queue.push_back(Event::PointerMoved(pos2(n(1), n(2)))),
            "wait" => self.wait = n(1) as u32,
            "secs" => self.until = Some(Instant::now() + Duration::from_secs_f32(n(1).max(0.0))),
            "key" => {
                let modifiers = match l.get(1).map(String::as_str) {
                    Some("ctrl") => Modifiers::COMMAND,
                    Some("alt") => Modifiers::ALT,
                    Some("shift") => Modifiers::SHIFT,
                    _ => Modifiers::NONE,
                };
                if let Some(key) = l.last().and_then(|s| Key::from_name(s)) {
                    for pressed in [true, false] {
                        self.queue.push_back(Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers });
                    }
                }
            }
            "style" => app.acts.push(Act::Load(Box::new(styles::template(n(1) as usize)), None)),
            "tab" => app.open_tab(TABS[n(1) as usize % 5].0),
            "advanced" => app.set_advanced(l.get(1).is_none_or(|x| x == "on")),
            "copy" => self.queue.push_back(Event::Copy),
            "paste" => self.queue.push_back(Event::Paste("x".into())),
            "theme" => {
                app.set.dark = !app.set.dark;
                apply(ctx, app.set.dark);
            }
            "size" => ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(n(1), n(2)))),
            "save" => {
                app.path = Some(l[1..].join(" ").into());
                println!("сохранено: {}", app.save(false));
            }
            "drop" => app.drop_file(Path::new(&l[1..].join(" "))),
            "wav" => app.export_wav_to(l[1..].join(" ").into()),
            "mp3" => app.export_mp3_to(l[1..].join(" ").into()),
            // Что с плагинами: список, работающие, окна и настройки в проекте.
            "plugs" => {
                if app.plugs.searching() {
                    self.lines.push_front(l);
                    return;
                }
                println!("{}: найдено {}, {:?}", l[1..].join(" "), app.plugs.list.len(), app.plugs.list.iter().filter(|_| app.plugs.rack.is_empty()).map(|f| format!("{}{}", f.classes.iter().map(|c| c.name.clone()).collect::<Vec<_>>().join("+"), f.bad.as_ref().map_or(String::new(), |b| format!(" ПЛОХО: {b}")))).collect::<Vec<_>>());
                for (id, v) in app.p.plugs() {
                    let x = app.plugs.rack.get(&id);
                    let knobs = x.map(|x| x.params().iter().take(4).map(|p| format!("{}={}", p.name, x.text(p.id, x.get(p.id)))).collect::<Vec<_>>().join(", "));
                    println!("  {} ({}): работает {}, задержка {}, настройки {} байт, {}", v.name, id, x.is_some(), x.map_or(0, |x| x.late()), v.state.len(), knobs.unwrap_or_default());
                }
                println!("  окна {:?}, не открылись {:?}", app.plugs.wins.iter().map(|w| w.look()).collect::<Vec<_>>(), app.plugs.broken().collect::<Vec<_>>());
            }
            // Внезапная смерть программы, как от сломанного плагина.
            "die" => std::process::abort(),
            // Окно плагина: `win click x y`, `win menu x y`, `win size ш в`, `win close`, `win shot @файл.bmp`.
            "win" => match app.plugs.wins.last() {
                Some(w) if l.get(1).is_some_and(|x| x == "shot") => {
                    if let Some((a, b, v)) = w.shot() {
                        let _ = std::fs::write(l[2..].join(" "), io::bmp_bytes(a, b, &v));
                    }
                }
                Some(w) => w.act(l.get(1).map_or("", String::as_str), n(2) as i32, n(3) as i32),
                None => println!("ОШИБКА: окна плагина нет"),
            },
            // Повернуть ручку так, как это делает окно плагина: `turn номер_плагина номер_ручки значение`.
            "turn" => {
                if let Some(x) = app.p.plugs().nth(n(1) as usize).and_then(|(id, _)| app.plugs.rack.get(&id)) {
                    x.set(n(2) as u32, n(3) as f64);
                }
            }
            "text" => self.queue.push_back(Event::Text(l[1..].join(" "))),
            "stems" => app.export_stems_to(l[1..].join(" ").into()),
            "job" => {
                // Ждём конца долгой работы.
                if app.job.is_some() {
                    self.lines.push_front(l);
                }
            }
            "log" => {
                let notes: usize = app.p.parts.iter().map(|x| x.notes.values().map(Vec::len).sum::<usize>()).sum();
                println!(
                    "{}: нот {notes}, дорожек {}, частей {}, играет {}, позиция {:.0}, тактов {}, эффектов {}, линий {}, звук {}, пик {:.2}",
                    l.get(1).map_or("", String::as_str),
                    app.p.tracks.len(),
                    app.p.parts.len(),
                    app.playing(),
                    app.pos(),
                    app.p.song_bars(),
                    app.p.tracks.iter().map(|t| t.fx.len()).sum::<usize>(),
                    app.p.autos.len(),
                    app.audio_err.clone().unwrap_or_else(|| format!("{:.0} Гц", app.out.as_ref().map_or(0.0, |o| o.sr))),
                    app.master_m[0]
                );
                println!("  размер {}, темп {}, длина {:.2} с, линия темпа {:?}", app.p.meter().name, app.p.bpm, app.song_secs(), app.p.autos.iter().find(|a| a.target == Target::Tempo).map(|a| &a.pts));
                println!("  вопрос {}, изменён {}, сообщение: {}", app.ask.is_some(), app.dirty(), app.toast.as_ref().map_or("", |t| &t.0));
            }
            "shot" => {
                self.shots.store(1, Relaxed);
                let (s, file) = (self.shots.clone(), l[1..].join(" "));
                ctx.request_screenshot(move |img| {
                    let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                    let _ = std::fs::write(&file, io::bmp_bytes(img.width(), img.height(), &rgba));
                    s.store(0, Relaxed);
                });
            }
            other => println!("неизвестная команда {other}"),
        }
    }
}
