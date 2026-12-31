#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Тактония: музыкальная студия для начинающих.
mod align;
mod audio;
mod bank;
mod banners;
mod catalog;
mod check;
mod chords;
mod takes;
#[allow(dead_code)]
mod codec;
mod dsp;
mod edit;
mod engine;
mod fx;
mod groups;
mod host;
mod hum;
mod ice;
mod io;
mod lang;
mod library;
mod media;
mod model;
mod params;
mod pieces;
mod plug;
mod plugcheck;
mod real;
mod recall;
mod ring;
mod slide;
mod styles;
mod tape;
mod tempo;
mod ui;
mod undertow;
mod voice;
mod vst3;
mod window;

use std::path::PathBuf;

/// Самопроверка интерфейса идёт в фоне: окна за краем экрана, фокус не трогаем, колонки молчат.
pub static QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn quiet() -> bool {
    QUIET.load(std::sync::atomic::Ordering::Relaxed)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let file = |i: usize| a.get(i).map(PathBuf::from);
    let r = match a.get(1).map(String::as_str) {
        // С номером проверяется одна часть: части можно запускать одновременно.
        Some("--check") => std::process::exit(if check::run(a.get(2).and_then(|s| s.parse().ok())) { 0 } else { 1 }),
        Some("--bench") => return check::bench(),
        // Проверка чужого плагина в отдельном процессе.
        Some("--probe") => return plug::probe(&file(2).unwrap_or_default()),
        Some("--render") => {
            let idx = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
            return check::render_style(a.get(2).map_or("demo.wav", String::as_str), idx);
        }
        // Значок точками, чтобы вложить его в готовый exe.
        Some("--icon") => {
            let _ = std::fs::write(a.get(2).map_or("icon.rgba", String::as_str), ui::app_icon().rgba);
            return;
        }
        Some("--drive") => ui::run(None, file(2)),
        _ => ui::run(file(1).filter(|p| p.exists()), None),
    };
    if let Err(e) = r {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Taktonia")
            .set_description(t!("The window did not open: {}. Updating the graphics driver usually helps", e))
            .show();
    }
}