//! Собирает звуковой банк Taktonia из открытых библиотек живых инструментов.
#[path = "../../../src/codec.rs"]
#[allow(dead_code)]
mod codec;
#[path = "../../../src/bank.rs"]
mod bank;
mod build;
mod enc;
mod list;
mod made;
mod prep;
mod read;

use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let s = |i: usize| a.get(i).map_or("", |x| x.as_str());
    let r = match s(0) {
        "unpack" => read::unpack(Path::new(s(1)), Path::new(s(2))).map(|n| println!("{}: {n} файлов", s(1))),
        "codec" => codec_test(&a[1..]),
        "presets" => read::Sf::open(Path::new(s(1))).map(|f| {
            for (b, p, n) in f.presets() {
                println!("{b}:{p} {n}");
            }
        }),
        // Из чего состоит инструмент SoundFont: ноты, длина, петля и громкость каждой записи.
        "zones" => read::Sf::open(Path::new(s(1))).map(|f| {
            for z in f.zones(s(2).parse().unwrap_or(0), s(3).parse().unwrap_or(0)) {
                let Ok((p, a, b)) = f.sample(z.sample) else { continue };
                let pk = p.ch[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
                println!("запись {} нота {:.2} клавиши {}-{} сила {}-{} {:.2} с, {} Гц, петля {a}-{b}, пик {pk:.2}", z.sample, z.root, z.lo, z.hi, z.vlo, z.vhi, p.len() as f32 / p.sr, p.sr);
            }
        }),
        "sfz" => read::sfz(Path::new(s(1))).map(|v| {
            for r in v {
                println!("{} root {} keys {}-{} vel {}-{} seq {} {}", r.file.display(), r.root, r.lo, r.hi, r.vlo, r.vhi, r.seq, r.file.exists());
            }
        }),
        "build" => build::build(Path::new(s(1)), Path::new(s(2)), &a[3.min(a.len())..]),
        // Насколько сильны разные кратные частоты: помогает понять, в какой октаве звучит запись.
        "tones" => read::audio(Path::new(s(1))).map(|p| {
            let hz: f32 = s(2).parse().unwrap_or(440.0);
            let m = prep::mono(&p);
            let x = &m[(p.sr * 0.1) as usize..((p.sr * 0.6) as usize).min(m.len())];
            for k in [0.25, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0f32] {
                let best = (-20..=20)
                    .map(|c| {
                        let w = std::f32::consts::TAU * hz * k * (1.0 + c as f32 * 0.001) / p.sr;
                        let (mut a, mut b) = (0.0f64, 0.0f64);
                        for (i, v) in x.iter().enumerate() {
                            let win = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
                            a += *v as f64 * win * (w as f64 * i as f64).cos();
                            b += *v as f64 * win * (w as f64 * i as f64).sin();
                        }
                        (a * a + b * b).sqrt() / x.len() as f64
                    })
                    .fold(0.0, f64::max);
                print!("x{k}: {:.0} дБ  ", 20.0 * (best + 1e-9).log10());
            }
            println!();
        }),
        "pack" => build::pack(Path::new(s(1)), Path::new(s(2))),
        _ => Err("команды: unpack, codec, presets, sfz, build, pack".into()),
    };
    if let Err(e) = r {
        eprintln!("ошибка: {e}");
        std::process::exit(1);
    }
}

/// Сжимает файлы и сравнивает с оригиналом: размер, скорость и шум по диапазонам.
fn codec_test(files: &[String]) -> read::Res<()> {
    for f in files {
        let mut p = read::audio(Path::new(f))?;
        let pk = p.ch.iter().flatten().fold(1e-9f32, |m, v| m.max(v.abs()));
        p.ch.iter_mut().flatten().for_each(|v| *v *= 0.89 / pk);
        let n = p.len().min(p.sr as usize * 8);
        p.ch.iter_mut().for_each(|c| c.truncate(n));
        let t = std::time::Instant::now();
        let d = enc::encode(&p.ch, p.sr, 24.0);
        let te = t.elapsed().as_secs_f32();
        let t = std::time::Instant::now();
        let back = codec::decode(&d, n, p.ch.len());
        let td = t.elapsed().as_secs_f32();
        let secs = n as f32 / p.sr;
        // Отношение сигнала к ошибке в полосах, посчитанное отдельным преобразованием.
        let c = p.ch.len();
        let (mut sig, mut err) = ([0f64; 5], [0f64; 5]);
        let mut dct = codec::Dct::new(1024);
        for b in 0..n / 1024 {
            let mut x: Vec<f32> = (0..1024).map(|i| p.ch[0][b * 1024 + i]).collect();
            let mut e: Vec<f32> = (0..1024).map(|i| x[i] - back[(b * 1024 + i) * c] as f32 / 32767.0).collect();
            dct.run(&mut x);
            dct.run(&mut e);
            for k in 0..1024 {
                let hz = k as f32 * p.sr / 2048.0;
                let z = [300.0, 1500.0, 5000.0, 10000.0].iter().filter(|h| hz > **h).count();
                sig[z] += (x[k] * x[k]) as f64;
                err[z] += (e[k] * e[k]) as f64;
            }
        }
        let snr: Vec<String> = (0..5).map(|i| format!("{:.0}", 10.0 * (sig[i] / err[i].max(1e-12)).log10())).collect();
        let name = Path::new(f).file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        println!(
            "{name}: {} кан., {secs:.1} с, {:.0} кбит/с, в {:.1} раза меньше 16 бит, запись {:.0}x, чтение {:.0}x, точность дБ {}",
            c,
            d.len() as f32 * 8.0 / secs / 1000.0,
            (n * c * 2) as f32 / d.len() as f32,
            secs / te,
            secs / td,
            snr.join("/")
        );
    }
    Ok(())
}
