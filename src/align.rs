//! Замер задержки: программа щёлкает в колонку, микрофон слушает, и видно, на сколько он опоздал.

/// Сколько щелчков в замере и сколько секунд между ними.
pub const TAPS: u32 = 8;
pub const GAP: f64 = 0.6;
/// Где искать ответ, в секундах от ожидаемого места щелчка.
const EARLY: f64 = -0.1;
const LATE: f64 = 0.45;
/// Шаг поиска.
const STEP: f64 = 0.0005;
/// Частота щелчка и длина окна, которым его слушаем.
const TONE: f64 = 1760.0;
const WINDOW: f64 = 0.004;

/// Сколько в записи щелчка в каждый момент: по точке на `STEP`.
fn glow(x: &[f32], sr: f64, from: f64, n: usize) -> Vec<f32> {
    let w = (WINDOW * sr) as i64;
    (0..n)
        .map(|k| {
            let at = ((from + k as f64 * STEP) * sr).round() as i64;
            let (mut a, mut b) = (0.0f64, 0.0f64);
            for i in at.max(0)..(at + w).min(x.len() as i64) {
                let (s, c) = (std::f64::consts::TAU * TONE * i as f64 / sr).sin_cos();
                a += x[i as usize] as f64 * s;
                b += x[i as usize] as f64 * c;
            }
            (a.hypot(b) / w as f64) as f32
        })
        .collect()
}

/// Общая картина всех щелчков: середина по силе, поэтому случайный стук ничего не портит.
fn fold(x: &[f32], sr: f64, first: f64) -> Vec<f32> {
    let n = ((LATE - EARLY) / STEP) as usize;
    let all: Vec<Vec<f32>> = (0..TAPS).map(|k| glow(x, sr, first + k as f64 * GAP + EARLY, n)).collect();
    (0..n)
        .map(|i| {
            let mut v: Vec<f32> = all.iter().map(|a| a[i]).collect();
            v.sort_by(f32::total_cmp);
            v[v.len() / 2]
        })
        .collect()
}

/// Самый крутой подъём: там щелчок начинается. Второе число говорит, насколько он громче всего остального.
fn rise(v: &[f32]) -> Option<(f64, f32)> {
    let top = v.iter().copied().fold(0.0f32, f32::max);
    // Эхо комнаты бывает не тише самого щелчка, поэтому берём первый большой подъём, а не самую высокую точку.
    let i = v.iter().position(|x| *x > top * 0.5)?;
    let frac = if i > 0 { (top * 0.5 - v[i - 1]) / (v[i] - v[i - 1]).max(1e-9) } else { 0.0 };
    let mut rest = v.to_vec();
    rest.sort_by(f32::total_cmp);
    Some(((i as f64 - 1.0 + frac as f64) * STEP + EARLY, top / rest[rest.len() / 2].max(1e-6)))
}

/// Щелчок метронома, как его играет движок.
pub fn click(sr: f64, n: usize) -> Vec<f32> {
    (0..n).map(|i| ((std::f64::consts::TAU * TONE * (i + 1) as f64 / sr).sin() * 0.3 * (-(i as f64) / (0.012 * sr)).exp()) as f32).collect()
}

/// На сколько секунд запись опаздывает. `first` это место в записи, где должен звучать первый щелчок.
pub fn delay(x: &[f32], sr: f32, first: f64) -> Option<f64> {
    let sr = sr as f64;
    let (at, sure) = rise(&fold(x, sr, first))?;
    if sure < 5.0 {
        return None;
    }
    // Сам способ тоже немного ошибается. Поправку даёт идеальная запись.
    let mut ideal = vec![0.0f32; ((GAP * TAPS as f64 + 1.0) * sr) as usize];
    let c = click(sr, (0.1 * sr) as usize);
    for k in 0..TAPS {
        let p = ((0.2 + k as f64 * GAP) * sr).round() as usize;
        ideal[p..p + c.len()].copy_from_slice(&c);
    }
    let (zero, _) = rise(&fold(&ideal, sr, 0.2))?;
    Some(at - zero)
}

/// Проверка для `--check`.
pub fn tests() -> Vec<(bool, String)> {
    let mut out = vec![];
    // Комната: щелчок приходит с опозданием, тише, с эхом, в шуме, и кто-то говорит.
    let room = |sr: f64, late: f64, loud: f32, noise: f32, voice: f32| {
        let mut r = crate::dsp::Rng(7);
        let n = ((GAP * TAPS as f64 + 1.5) * sr) as usize;
        let mut v: Vec<f32> = (0..n).map(|i| r.bi() * noise + (i as f64 / sr * 190.0 * std::f64::consts::TAU).sin() as f32 * voice * (i as f64 / sr * 3.0).sin().max(0.0) as f32).collect();
        let c = click(sr, (0.1 * sr) as usize);
        for k in 0..TAPS {
            for (echo, g) in [(0.0, 1.0f32), (0.011, 0.5), (0.023, 0.35), (0.041, 0.2)] {
                let p = ((0.5 + k as f64 * GAP + late + echo) * sr).round() as usize;
                c.iter().enumerate().filter(|x| p + x.0 < n).for_each(|(i, x)| v[p + i] += x * g * loud);
            }
        }
        v
    };
    let mut worst = 0.0f64;
    for (sr, late, loud, noise, voice) in [
        (48000.0, 0.0, 1.0, 0.0, 0.0),
        (48000.0, 0.032, 0.3, 0.004, 0.0),
        (44100.0, 0.187, 0.1, 0.003, 0.05),
        (16000.0, 0.31, 0.2, 0.004, 0.1),
        (48000.0, -0.02, 0.5, 0.01, 0.1),
    ] {
        match delay(&room(sr, late, loud, noise, voice), sr as f32, 0.5) {
            Some(d) => worst = worst.max((d - late).abs()),
            None => worst = f64::MAX,
        }
    }
    out.push((worst < 0.0015, format!("задержка микрофона: пять комнат, ошибка не больше {:.2} мс", worst * 1000.0)));
    let deaf = delay(&room(48000.0, 0.03, 0.0, 0.01, 0.2), 48000.0, 0.5);
    let empty = delay(&vec![0.0; 300_000], 48000.0, 0.5);
    out.push((deaf.is_none() && empty.is_none(), format!("задержка микрофона: без щелчков честно не отвечает: {deaf:?}, {empty:?}")));
    out
}