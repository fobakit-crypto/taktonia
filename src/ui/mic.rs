//! Подготовка к записи: какой микрофон, отсчёт перед стартом и замер задержки.
use super::*;
use crate::align;

/// Настройки записи и то, что нужно их окнам.
#[derive(Default)]
pub struct MicUi {
    /// Микрофоны компьютера. Список читается, когда открывают меню.
    names: Vec<String>,
    seen: Option<Instant>,
    /// Микрофон слушают просто так, чтобы проверить громкость.
    test: Option<Mic>,
    /// Открыто окно замера.
    pub align: Option<Align>,
}

/// Окно замера задержки.
#[derive(Default)]
pub struct Align {
    /// Идёт замер: микрофон и когда начали.
    run: Option<(Mic, Instant)>,
    /// Чем кончился прошлый: задержка в секундах или причина неудачи.
    done: Option<Result<f64, String>>,
}

/// Обычная задержка звуковой карты сверх той, о которой говорит Windows. В секундах.
const USUAL: f64 = 0.012;

pub fn one_bar() -> u8 {
    1
}

impl App {
    /// Сколько ударов отсчёта осталось. Ноль значит, что отсчёта нет.
    pub fn counting(&self) -> f32 {
        f32::from_bits(self.shared.count.load(Relaxed))
    }

    /// Идёт ли сама музыка, а не отсчёт перед ней.
    pub fn rolling(&self) -> bool {
        self.playing() && self.counting() <= 0.0
    }

    /// Начинает с тика `tick`, перед этим щёлкает отсчёт, если он включён.
    pub fn count_from(&mut self, tick: f64) {
        self.shared.start_ns.store(0, Relaxed);
        let beats = self.set.count_in as u32 * self.p.meter().count;
        if beats == 0 {
            return self.play_from(tick);
        }
        if self.tx.is_none() {
            self.connect();
        }
        self.sync_audio();
        self.cursor = tick;
        self.shared.set_pos(tick);
        // Счётчик ставим сразу, чтобы цифра появилась вместе с нажатием.
        self.shared.count.store((beats as f32).to_bits(), Relaxed);
        self.send(Cmd::Count(self.mode(), tick, beats));
        self.asked = Some((true, Instant::now()));
        self.done[0] = true;
    }

    /// Пара «микрофон и колонки», для которой меряли задержку.
    fn pair(&self, mic: &str) -> String {
        format!("{mic} > {}", self.out.as_ref().map_or("", |o| o.name.as_str()))
    }

    /// Все измеренные задержки, в миллисекундах.
    pub fn lags(&self) -> Vec<i32> {
        self.set.lags.iter().map(|x| (x.1 * 1000.0).round() as i32).collect()
    }

    fn lag(&self, mic: &str) -> Option<f64> {
        let k = self.pair(mic);
        self.set.lags.iter().find(|x| x.0 == k).map(|x| x.1 as f64)
    }

    /// С какой секунды записи начинается музыка. `lead` это грубая оценка на случай, если часы молчат.
    pub fn cut_at(&self, mic: &Mic, lead: f64) -> f64 {
        let start = self.shared.start_ns.load(Relaxed) as i64;
        let exact = mic.zero().filter(|_| start > 0).map(|z| (start - z) as f64 / 1e9);
        // Без часов остаётся прежняя догадка: с ней голос может стоять неточно.
        let base = exact.filter(|x| (0.0..mic.seconds() as f64 + 1.0).contains(x)).unwrap_or(lead + 0.038);
        (base + self.lag(&mic.name).unwrap_or(USUAL)).max(0.0)
    }

    /// Меню рядом с кнопкой записи голоса.
    pub fn mic_menu(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.set_width(310.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        // Меню открыли заново: микрофон могли только что воткнуть.
        if self.mics.seen.is_none_or(|t| t.elapsed() > Duration::from_millis(500)) {
            self.mics.names = audio::mics();
        }
        self.mics.seen = Some(Instant::now());
        menu_head(ui, &th, "Microphone");
        let mut want = None;
        if choice(ui, &th, tr("Same as in Windows"), self.set.mic.is_none()) {
            want = Some(None);
        }
        for n in self.mics.names.clone() {
            let short = fit(ui.painter(), &n, font(14.0), 250.0);
            if choice(ui, &th, &short, self.set.mic.as_ref() == Some(&n)) {
                want = Some(Some(n));
            }
        }
        if let Some(w) = want {
            self.set.mic = w;
            self.save_settings();
            if self.mics.test.take().is_some() {
                self.test_mic();
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let on_ = self.mics.test.is_some();
            let r = btn(ui, &th, if on_ { "Stop the check" } else { "Check the microphone" }, Look::Lamp(on_));
            hint(&r, "Turns the microphone on for a moment. The bar moves when it hears you, nothing is recorded");
            if r.clicked() {
                if on_ {
                    self.mics.test = None;
                } else {
                    self.test_mic();
                }
            }
            if let Some(m) = &self.mics.test {
                level(ui, &th, m.level(), ui.available_width());
                ui.ctx().request_repaint();
            }
        });
        ui.add_space(4.0);
        ui.separator();
        menu_head(ui, &th, "Count before recording");
        let tip = "Clicks before the music starts, so you have time to get ready";
        if let Some(i) = seg(ui, &th, self.set.count_in.min(2) as usize, &[("Off", tip), ("1 bar", tip), ("2 bars", tip)]) {
            self.set.count_in = i as u8;
            self.save_settings();
        }
        ui.add_space(4.0);
        ui.separator();
        let name = self.set.mic.clone().or_else(|| self.set.last_mic.clone()).unwrap_or_default();
        let now = self.lag(&name).map_or(tr("Not measured yet").to_string(), |x| t!("{} ms", format!("{:.0}", x * 1000.0)));
        if item_raw(ui, tr("Match my voice to the music"), &now, "Match my voice to the music") {
            self.mics.align = Some(Align::default());
            ui.close();
        }
    }

    fn test_mic(&mut self) {
        match Mic::start(self.set.mic.as_deref()) {
            Ok(m) => self.mics.test = Some(m),
            Err(e) => self.note(t!("{}. Check the microphone and its permission in Windows settings", e), true),
        }
    }

    /// Каждый кадр: закрытое меню выключает микрофон, готовый замер считается, выдернутый микрофон останавливает запись.
    pub fn mic_frame(&mut self, ctx: &Context) {
        if self.mics.seen.is_some_and(|t| t.elapsed() > Duration::from_millis(500)) {
            self.mics.seen = None;
            self.mics.test = None;
        }
        if self.mic.as_ref().is_some_and(|r| r.mic.broken.load(Relaxed)) {
            self.stop();
            self.note(tr("The microphone was disconnected. What it heard before that is kept"), true);
        }
        self.align_window(ctx);
        self.count_big(ctx);
    }

    /// Большая цифра отсчёта посреди окна.
    fn count_big(&self, ctx: &Context) {
        let left = self.counting();
        if left <= 0.0 || self.mics.align.is_some() {
            return;
        }
        let th = self.th();
        let c = ctx.content_rect().center();
        let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("count")));
        let b = Rect::from_center_size(c, vec2(168.0, 168.0));
        p.rect(b, 12, th.panel, Stroke::new(1.0, th.line), StrokeKind::Inside);
        // Цифра чуть больше в момент щелчка, поэтому ритм виден и без звука.
        let beat = if lively() { left.fract().powi(3) } else { 0.0 };
        p.text(c, Align2::CENTER_CENTER, format!("{:.0}", left.ceil()), bold(92.0 + 12.0 * beat), th.text);
        ctx.request_repaint();
    }

    fn align_window(&mut self, ctx: &Context) {
        let Some(mut a) = self.mics.align.take() else { return };
        let th = self.th();
        if a.run.as_ref().is_some_and(|r| r.1.elapsed().as_secs_f64() > align::GAP * align::TAPS as f64 + 0.9) {
            let (mic, _) = a.run.take().unwrap_or_else(|| unreachable!());
            a.done = Some(self.measure(mic));
        }
        let mut shut = false;
        let m = Modal::new(Id::unique("align")).frame(self.modal()).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            title(ui, "Match my voice to the music", 18.0);
            let say = "Sound takes time to get into the computer, so a recorded voice can lag behind the music. Taktonia clicks eight times, listens with the microphone and removes that delay for good";
            ui.label(RichText::new(tr(say)).font(font(13.5)).color(th.dim));
            ui.label(RichText::new(tr("Hold the microphone close to a speaker or to one side of the headphones and keep quiet for five seconds")).font(font(13.5)).color(th.text));
            if let Some((mic, at)) = &a.run {
                level(ui, &th, mic.level(), 440.0);
                let n = (at.elapsed().as_secs_f64() / align::GAP) as u32 + 1;
                label(ui, &t!("Listening: {} of {}", n.min(align::TAPS), align::TAPS), 13.0, th.dim);
                ui.ctx().request_repaint();
            }
            match &a.done {
                Some(Ok(v)) => label(ui, &t!("Done. The delay is {} ms, and every new recording will land in time", format!("{:.0}", v * 1000.0)), 13.5, th.good),
                Some(Err(e)) => drop(ui.label(RichText::new(e).font(font(13.5)).color(th.bad))),
                None => {}
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let good = matches!(a.done, Some(Ok(_)));
                if a.run.is_none() && btn(ui, &th, if a.done.is_some() { "Measure again" } else { "Measure" }, if good { Look::Key } else { Look::Main }).clicked() {
                    self.stop();
                    match Mic::start(self.set.mic.as_deref()) {
                        Ok(mic) => {
                            self.shared.start_ns.store(0, Relaxed);
                            self.send(Cmd::Taps(align::TAPS, align::GAP));
                            a = Align { run: Some((mic, Instant::now())), done: None };
                        }
                        Err(e) => a.done = Some(Err(t!("{}. Check the microphone and its permission in Windows settings", e))),
                    }
                }
                if btn(ui, &th, if good { "Done" } else { "Cancel" }, if good { Look::Main } else { Look::Key }).clicked() {
                    shut = true;
                }
            });
        });
        if shut || m.should_close() {
            if a.run.is_some() {
                self.send(Cmd::Stop);
            }
            return;
        }
        self.mics.align = Some(a);
    }

    /// Замер окончен: ищем щелчки в записи.
    fn measure(&mut self, mic: Mic) -> Result<f64, String> {
        let start = self.shared.start_ns.load(Relaxed) as i64;
        let zero = mic.zero().filter(|_| start > 0).ok_or(tr("The sound card did not answer. Try again"))?;
        let name = mic.name.clone();
        let s = mic.finish();
        let v: Vec<f32> = s.l.iter().zip(&s.r).map(|(a, b)| (a + b) * 0.5).collect();
        let late = align::delay(&v, s.sr, (start - zero) as f64 / 1e9)
            .ok_or(tr("The microphone did not hear the clicks. Turn the sound up, move the microphone closer and try again"))?;
        let k = self.pair(&name);
        self.set.lags.retain(|x| x.0 != k);
        self.set.lags.push((k, late as f32));
        // Старые пары забываем: устройств много не бывает.
        let extra = self.set.lags.len().saturating_sub(12);
        self.set.lags.drain(..extra);
        self.set.last_mic = Some(name);
        self.save_settings();
        Ok(late)
    }
}

/// Полоска громкости микрофона.
pub fn level(ui: &mut Ui, th: &Th, lv: f32, w: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(w, CTL), Sense::hover());
    let bar = Rect::from_center_size(r.center(), vec2(w, 6.0));
    ui.painter().rect_filled(bar, 1, th.well);
    let f = Rect::from_min_size(bar.min, vec2(bar.width() * lv.min(1.0).sqrt(), bar.height()));
    ui.painter().rect_filled(f, 1, if lv > 0.95 { th.bad } else { th.dim });
}