//! «Верни, что я сыграл»: последняя минута игры на клавишах, даже если запись не включали.
use crate::model::*;

/// Одна сыгранная нота. Время в секундах от запуска программы.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Played {
    pub track: u32,
    pub key: u8,
    pub vel: f32,
    pub on: f64,
    pub off: Option<f64>,
    /// Паттерн и место в нём, если в этот миг играла музыка.
    pub at: Option<(u32, f64)>,
}

/// Сколько секунд помним.
pub const KEEP: f64 = 60.0;
/// Такая пауза отделяет одну попытку от другой.
const REST: f64 = 6.0;

#[derive(Default)]
pub struct Recall {
    notes: Vec<Played>,
}

impl Recall {
    pub fn press(&mut self, n: Played) {
        self.release(n.track, n.key, n.on);
        self.notes.retain(|x| x.on > n.on - KEEP);
        self.notes.push(n);
    }

    pub fn release(&mut self, track: u32, key: u8, at: f64) {
        for x in self.notes.iter_mut().filter(|x| x.track == track && x.key == key && x.off.is_none()) {
            x.off = Some(at);
        }
    }

    pub fn clear(&mut self) {
        self.notes.clear();
    }

    /// Последняя попытка: всё после самой свежей долгой паузы.
    pub fn phrase(&self) -> &[Played] {
        let mut from = self.notes.len().saturating_sub(1);
        while from > 0 {
            let before = self.notes[..from].iter().map(|x| x.off.unwrap_or(x.on)).fold(f64::MIN, f64::max);
            if self.notes[from].on - before > REST {
                break;
            }
            from -= 1;
        }
        &self.notes[from..]
    }

    /// Кладёт последнюю попытку в проект. Ответ: паттерн, новый ли он, и сколько нот легло.
    pub fn restore(&mut self, p: &mut Project, now: f64, name: &str) -> Option<(usize, bool, usize)> {
        let list: Vec<Played> = self.phrase().iter().filter(|x| p.tracks.iter().any(|t| t.id == x.track)).copied().collect();
        let first = list.first()?;
        let bar = p.bar();
        let per_sec = p.bpm as f64 / 60.0 * PPQ as f64;
        let long = |x: &Played| (x.off.unwrap_or(now) - x.on).max(0.0) * per_sec;
        // Играли поверх одного паттерна: ноты встают туда, где их нажимали.
        let same = first.at.map(|a| a.0).filter(|id| list.iter().all(|x| x.at.is_some_and(|a| a.0 == *id)));
        let part = same.and_then(|id| p.parts.iter().position(|x| x.id == id));
        let (i, fresh) = match part {
            Some(i) => (i, false),
            None => {
                let end = list.iter().map(|x| (x.on - first.on) * per_sec + long(x)).fold(1.0, f64::max);
                let bars = (end / bar as f64).ceil().clamp(1.0, MAX_BARS as f64) as u32;
                (p.add_part(name, bars), true)
            }
        };
        let total = p.parts[i].ticks(bar);
        let mut n = 0;
        for x in &list {
            let (t, len) = if fresh {
                // Живой ритм не трогаем: выровнять по сетке можно потом одной кнопкой.
                (((x.on - first.on) * per_sec).round() as u32, long(x).round() as u32)
            } else {
                let near = |v: f64| (v / STEP as f64).round() as u32 * STEP;
                (near(x.at.map_or(0.0, |a| a.1)) % total, near(long(x)))
            };
            if t >= total {
                continue;
            }
            let note = Note { t, len: len.clamp(if fresh { STEP / 2 } else { STEP }, total - t), key: x.key, vel: x.vel.clamp(0.05, 1.0), ..Note::default() };
            let v = p.parts[i].notes.entry(x.track).or_default();
            v.retain(|q| !(q.t == t && q.key == x.key));
            v.push(note);
            n += 1;
        }
        self.clear();
        Some((i, fresh, n))
    }
}

pub fn tests() -> Vec<(bool, String)> {
    let mut v = vec![];
    let mut p = crate::styles::blank();
    p.bpm = 120.0;
    let id = p.tracks[6].id;
    let hit = |on: f64, off: f64, key: u8, at: Option<(u32, f64)>| Played { track: id, key, vel: 0.7, on, off: Some(off), at };
    let mut r = Recall::default();
    r.press(hit(1.0, 1.4, 50, None));
    // После долгой паузы начинается новая попытка, старая в неё не попадает.
    for (k, key) in [60u8, 64, 67, 72, 76].into_iter().enumerate() {
        r.press(hit(20.0 + k as f64, 20.9 + k as f64, key, None));
    }
    let n = r.phrase().len();
    let before = p.parts.len();
    let got = r.restore(&mut p, 30.0, "Played");
    let notes = got.map(|g| p.parts[g.0].notes[&id].clone()).unwrap_or_default();
    let exact = notes.iter().enumerate().all(|(k, x)| x.t == k as u32 * PPQ * 2 && (x.len as i32 - 173).abs() <= 1);
    v.push((n == 5 && got == Some((before, true, 5)) && p.parts[before].bars == 3 && exact, format!("Сыгранное возвращается новым паттерном: {got:?}, нот {n}")));
    v.push((r.phrase().is_empty() && r.restore(&mut p, 31.0, "").is_none(), "Второй раз то же самое не вставляется".into()));
    // Поверх играющего паттерна: на свои места и по сетке.
    let part = p.parts[0].id;
    r.press(hit(40.0, 40.2, 60, Some((part, 26.0))));
    r.press(hit(40.5, 40.8, 62, Some((part, 95.0))));
    let got = r.restore(&mut p, 41.0, "");
    let t: Vec<u32> = p.parts[0].notes[&id].iter().map(|x| x.t).collect();
    v.push((got == Some((0, false, 2)) && t == [24, 96], format!("Поверх паттерна ноты встают на свои места: {t:?}")));
    // Помнит минуту, не больше, и терпит удалённую дорожку.
    for k in 0..200 {
        r.press(hit(100.0 + k as f64, 100.5 + k as f64, 60, None));
    }
    let many = r.phrase().len();
    p.remove_track(6);
    v.push((many <= 61 && many >= 59 && r.restore(&mut p, 300.0, "").is_none(), format!("Помнит последнюю минуту: {many} нот")));
    v
}