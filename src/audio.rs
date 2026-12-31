//! Звуковая карта, микрофон и MIDI-клавиатура.
use crate::lang::tr;
use crate::t;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, Sample as _, SampleFormat, SizedSample, Stream, StreamConfig};

use crate::engine::{Cmd, Engine, Live, Shared, Snapshot};
use crate::voice::Sample;

/// Когда прозвучал или прозвучит самый первый отсчёт потока. Время каждого куска звуковая карта называет
/// с дрожью в несколько миллисекунд, поэтому берём среднее по многим.
#[derive(Default)]
struct Steady {
    zero: f64,
    seen: u32,
}

impl Steady {
    /// Первые куски приходят, пока устройство ещё раскачивается: им верим меньше.
    const WARM: u32 = 12;

    /// Карта сказала, что отсчёт номер `frame` звучит в `at` наносекунд.
    fn hear(&mut self, at: i64, frame: u64, sr: f32) {
        if at <= 0 {
            return;
        }
        let zero = at as f64 - frame as f64 / sr as f64 * 1e9;
        self.seen = self.seen.saturating_add(1);
        // Большой скачок это сбой или уснувший компьютер, считаем заново.
        if self.seen <= Self::WARM || (zero - self.zero).abs() > 60e6 {
            self.seen = self.seen.min(Self::WARM);
            self.zero = zero;
            return;
        }
        self.zero += (zero - self.zero) / (self.seen - Self::WARM + 1).min(300) as f64;
    }

    fn at(&self, frame: u64, sr: f32) -> i64 {
        (self.zero + frame as f64 / sr as f64 * 1e9) as i64
    }
}

pub struct Output {
    _stream: Stream,
    pub sr: f32,
    pub name: String,
    /// Наушники выдернули или устройство сменилось.
    pub broken: Arc<AtomicBool>,
}

/// Частота звука для ушей фоновой проверки.
static LOOP_SR: AtomicU32 = AtomicU32::new(0);

fn build<T: SizedSample + FromSample<f32> + Send + 'static>(
    dev: &Device,
    cfg: StreamConfig,
    mut live: Live,
    broken: Arc<AtomicBool>,
) -> Result<Stream, String> {
    let ch = cfg.channels as usize;
    let mut buf = vec![0.0f32; 1024 * 2];
    let quiet = crate::quiet();
    let sr = cfg.sample_rate as f32;
    LOOP_SR.store(sr.to_bits(), Relaxed);
    let (mut steady, mut total) = (Steady::default(), 0u64);
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], i: &cpal::OutputCallbackInfo| {
            // Когда этот кусок дойдёт до ушей.
            steady.hear(i.timestamp().playback.as_nanos() as i64, total, sr);
            for part in data.chunks_mut(1024 * ch) {
                let n = part.len() / ch;
                let at = steady.at(total, sr);
                live.fill(&mut buf[..n * 2], at);
                if quiet {
                    overhear(&buf[..n * 2], at, sr);
                }
                total += n as u64;
                for (f, s) in part.chunks_mut(ch).zip(buf.chunks(2)) {
                    if ch == 1 {
                        f[0] = T::from_sample((s[0] + s[1]) * 0.5);
                        continue;
                    }
                    for (c, o) in f.iter_mut().enumerate() {
                        *o = T::from_sample(if c < 2 { s[c] } else { 0.0 });
                    }
                }
            }
            if quiet {
                data.fill(T::EQUILIBRIUM);
            }
        },
        move |e| {
            if !matches!(e.kind(), cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied) {
                broken.store(true, Relaxed);
            }
        },
        None,
    )
    .map_err(|e| t!("Could not open audio: {}", e))
}

pub fn start(shared: Arc<Shared>, snap: Snapshot) -> Result<(Output, Sender<Cmd>), String> {
    let host = cpal::default_host();
    let dev = host.default_output_device().ok_or(tr("No speakers or headphones found"))?;
    let sup = dev.default_output_config().map_err(|e| t!("The audio device does not respond: {}", e))?;
    let fmt = sup.sample_format();
    let cfg: StreamConfig = sup.into();
    let sr = cfg.sample_rate as f32;
    let name = dev.description().map(|x| x.name().to_string()).unwrap_or_default();
    let (tx, rx) = channel();
    let live = Live { engine: Engine::new(sr, snap), shared, rx };
    let broken = Arc::new(AtomicBool::new(false));
    let b = broken.clone();
    let stream = match fmt {
        SampleFormat::F32 => build::<f32>(&dev, cfg, live, b),
        SampleFormat::F64 => build::<f64>(&dev, cfg, live, b),
        SampleFormat::I16 => build::<i16>(&dev, cfg, live, b),
        SampleFormat::I32 => build::<i32>(&dev, cfg, live, b),
        SampleFormat::U16 => build::<u16>(&dev, cfg, live, b),
        SampleFormat::U8 => build::<u8>(&dev, cfg, live, b),
        f => Err(t!("Unsupported audio device format: {}", f)),
    }?;
    stream.play().map_err(|e| t!("Audio did not start: {}", e))?;
    Ok((Output { _stream: stream, sr, name, broken }, tx))
}

/// Что услышал микрофон.
#[derive(Default)]
struct Heard {
    v: Vec<f32>,
    clock: Steady,
}

impl Heard {
    /// Новый кусок записи. `at` это время его первого отсчёта в наносекундах.
    fn push(&mut self, at: i64, ch: usize, sr: f32, part: impl Iterator<Item = f32>) {
        self.clock.hear(at, (self.v.len() / ch) as u64, sr);
        self.v.extend(part);
    }
}

/// Запись с микрофона. Включается только кнопками записи.
pub struct Mic {
    /// В фоновой проверке микрофона нет: вместо него запись слышит саму программу.
    stream: Option<Stream>,
    data: Arc<Mutex<Heard>>,
    ch: usize,
    sr: f32,
    pub name: String,
    /// Микрофон выдернули.
    pub broken: Arc<AtomicBool>,
}

/// Уши фоновой проверки: сюда попадает звук, который ушёл бы в колонки.
static LOOP: Mutex<Option<Arc<Mutex<Heard>>>> = Mutex::new(None);
/// На сколько наносекунд эти уши опаздывают.
const LOOP_LATE: i64 = 37_000_000;

fn overhear(buf: &[f32], at: i64, sr: f32) {
    if let Some(h) = LOOP.lock().ok().and_then(|g| g.clone()) {
        if let Ok(mut h) = h.lock() {
            h.push(at + LOOP_LATE, 1, sr, buf.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5));
        }
    }
}

/// Имена всех микрофонов.
pub fn mics() -> Vec<String> {
    let list = cpal::default_host().input_devices().map(|d| d.filter_map(|x| x.description().ok()).map(|x| x.name().to_string()).collect::<Vec<_>>());
    let mut v = list.unwrap_or_default();
    v.dedup();
    v
}

fn build_in<T: SizedSample + Send + 'static>(dev: &Device, cfg: StreamConfig, data: Arc<Mutex<Heard>>, broken: Arc<AtomicBool>) -> Result<Stream, String>
where
    f32: FromSample<T>,
{
    let (ch, sr) = (cfg.channels.max(1) as usize, cfg.sample_rate as f32);
    dev.build_input_stream(
        cfg,
        move |d: &[T], i: &cpal::InputCallbackInfo| {
            if let Ok(mut v) = data.lock() {
                v.push(i.timestamp().capture.as_nanos() as i64, ch, sr, d.iter().map(|s| f32::from_sample(*s)));
            }
        },
        move |e| {
            if !matches!(e.kind(), cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied) {
                broken.store(true, Relaxed);
            }
        },
        None,
    )
    .map_err(|e| t!("Could not open the microphone: {}", e))
}

impl Mic {
    /// Включает микрофон с этим именем, а если такого больше нет, то обычный.
    pub fn start(want: Option<&str>) -> Result<Self, String> {
        if crate::quiet() {
            let data = Arc::new(Mutex::new(Heard::default()));
            *LOOP.lock().map_err(|e| e.to_string())? = Some(data.clone());
            return Ok(Self { stream: None, data, ch: 1, sr: f32::from_bits(LOOP_SR.load(Relaxed)), name: "loop".into(), broken: Arc::default() });
        }
        let host = cpal::default_host();
        let name = |d: &Device| d.description().map(|x| x.name().to_string()).unwrap_or_default();
        let own = want.and_then(|w| host.input_devices().ok()?.find(|d| name(d) == w));
        let dev = own.or_else(|| host.default_input_device()).ok_or(tr("No microphone found"))?;
        let name = name(&dev);
        let sup = dev.default_input_config().map_err(|e| t!("The microphone does not respond: {}", e))?;
        let fmt = sup.sample_format();
        let cfg: StreamConfig = sup.into();
        let (ch, sr) = (cfg.channels.max(1) as usize, cfg.sample_rate as f32);
        // Место на минуту сразу, чтобы не выделять память во время записи.
        let data = Arc::new(Mutex::new(Heard { v: Vec::with_capacity(sr as usize * ch * 60), ..Heard::default() }));
        let broken = Arc::new(AtomicBool::new(false));
        let (d, b) = (data.clone(), broken.clone());
        let stream = match fmt {
            SampleFormat::F32 => build_in::<f32>(&dev, cfg, d, b),
            SampleFormat::I16 => build_in::<i16>(&dev, cfg, d, b),
            SampleFormat::I32 => build_in::<i32>(&dev, cfg, d, b),
            SampleFormat::U16 => build_in::<u16>(&dev, cfg, d, b),
            f => Err(t!("Unsupported microphone format: {}", f)),
        }?;
        stream.play().map_err(|e| t!("The microphone did not start: {}", e))?;
        Ok(Self { stream: Some(stream), data, ch, sr, name, broken })
    }

    /// Громкость последних долей секунды, для индикатора.
    pub fn level(&self) -> f32 {
        self.data.lock().map_or(0.0, |d| d.v.iter().rev().take(2048).fold(0.0f32, |m, v| m.max(v.abs())))
    }

    pub fn seconds(&self) -> f32 {
        self.data.lock().map_or(0.0, |d| d.v.len() as f32 / self.ch as f32 / self.sr)
    }

    /// Когда прозвучал первый отсчёт записи, по тем же часам, что и у колонок.
    pub fn zero(&self) -> Option<i64> {
        self.data.lock().ok().filter(|d| d.clock.seen > 0).map(|d| d.clock.at(0, self.sr))
    }

    pub fn finish(self) -> Sample {
        drop(self.stream);
        if let Ok(mut g) = LOOP.lock() {
            *g = None;
        }
        let d = self.data.lock().map(|mut d| std::mem::take(&mut d.v)).unwrap_or_default();
        let one = |k: usize| d.chunks_exact(self.ch).map(|f| f[k]).collect::<Vec<f32>>();
        let (mut l, mut r) = (one(0), one(1.min(self.ch - 1)));
        // У звуковых карт микрофон часто воткнут в один вход из двух. Голос всё равно должен стоять посередине.
        let power = |v: &[f32]| v.iter().map(|x| (x * x) as f64).sum::<f64>();
        let (a, b) = (power(&l), power(&r));
        if a < b * 1e-3 {
            l.clone_from(&r);
        } else if b < a * 1e-3 {
            r.clone_from(&l);
        }
        Sample::new(self.sr, l, r)
    }
}
/// Событие с MIDI-клавиатуры: нажатие (сила > 0) или отпускание.
pub type Key = (u8, f32);

pub struct Midi {
    _conns: Vec<midir::MidiInputConnection<()>>,
    pub names: Vec<String>,
    pub rx: Receiver<Key>,
}

pub fn midi_in(ctx: eframe::egui::Context) -> Midi {
    let (tx, rx) = channel();
    let (mut conns, mut names) = (vec![], vec![]);
    let count = midir::MidiInput::new("Taktonia").map(|m| m.ports().len()).unwrap_or(0);
    for i in 0..count {
        let Ok(input) = midir::MidiInput::new("Taktonia") else { continue };
        let ports = input.ports();
        let Some(port) = ports.get(i) else { continue };
        let name = input.port_name(port).unwrap_or_default();
        let (tx, ctx) = (tx.clone(), ctx.clone());
        let conn = input.connect(
            port,
            "taktonia-in",
            move |_, m, _| {
                if m.len() >= 3 {
                    let on = m[0] >> 4 == 9 && m[2] > 0;
                    if on || m[0] >> 4 == 8 || m[0] >> 4 == 9 {
                        let _ = tx.send((m[1] & 0x7F, if on { m[2] as f32 / 127.0 } else { 0.0 }));
                        ctx.request_repaint();
                    }
                }
            },
            (),
        );
        if let Ok(c) = conn {
            conns.push(c);
            names.push(name);
        }
    }
    Midi { _conns: conns, names, rx }
}
