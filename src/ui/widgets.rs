//! Палитра, шрифты, иконки, ручки, кнопки и стрелочный индикатор.
//! Образец для всего вида: студийный пульт. Корпус нейтральный, цвет живёт только в нотах и блоках.
use eframe::egui::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::catalog::Pic;
use crate::lang::tr;
use crate::params::{PDef, Unit};
use crate::t;

#[derive(Clone, Copy)]
pub struct Th {
    /// Углубления: сетка, нотный стан, дисплей.
    pub well: Color32,
    /// Корпус.
    pub panel: Color32,
    /// Модуль на корпусе.
    pub card: Color32,
    /// Клавиша.
    pub key: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub mute: Color32,
    /// Янтарная лампа: включено, линия воспроизведения.
    pub lamp: Color32,
    pub good: Color32,
    pub bad: Color32,
}

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const GRAPHITE: Th = Th {
    well: c(14, 14, 15),
    panel: c(23, 23, 24),
    card: c(30, 30, 32),
    key: c(43, 43, 46),
    line: c(50, 50, 53),
    text: c(237, 237, 238),
    dim: c(166, 166, 171),
    mute: c(128, 128, 134),
    lamp: c(226, 162, 78),
    good: c(118, 176, 140),
    bad: c(214, 88, 78),
};

pub const ALUMINIUM: Th = Th {
    well: c(248, 248, 249),
    panel: c(222, 222, 225),
    card: c(235, 235, 237),
    key: c(250, 250, 251),
    line: c(196, 196, 201),
    text: c(24, 24, 26),
    dim: c(76, 76, 81),
    mute: c(100, 100, 106),
    lamp: c(166, 92, 12),
    good: c(38, 112, 70),
    bad: c(186, 48, 40),
};

const INK: Color32 = c(20, 20, 21);
const IVORY: Color32 = c(232, 229, 221);

/// Приглушённые пигменты для нот и блоков. Первый для ударных, остальные для мелодических дорожек.
pub const COLORS: [Color32; 10] = [
    c(203, 188, 158),
    c(112, 149, 184),
    c(126, 165, 135),
    c(196, 124, 96),
    c(155, 127, 172),
    c(200, 161, 92),
    c(95, 156, 156),
    c(190, 126, 140),
    c(152, 159, 100),
    c(136, 144, 158),
];

pub fn col(i: usize) -> Color32 {
    COLORS[i % COLORS.len()]
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)) as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

pub fn alpha(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a)
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Bahnschrift, экранный вариант DIN: тем же рисунком подписывают настоящие приборы.
/// Есть в каждой Windows 10 и новее, запасной вариант Segoe UI.
pub fn setup_fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_default().join("Fonts");
    let mut normal = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut heavy = normal.clone();
    for (name, file, weight, thick) in [
        ("segoe", "segoeui.ttf", None, false),
        ("segoe-bold", "seguisb.ttf", None, true),
        ("din", "bahnschrift.ttf", Some(400.0), false),
        ("din-bold", "bahnschrift.ttf", Some(600.0), true),
    ] {
        if let Ok(d) = std::fs::read(dir.join(file)) {
            let mut data = FontData::from_owned(d);
            if let Some(w) = weight {
                data.tweak.coords = epaint::text::VariationCoords::new([(b"wght", w)]);
            }
            if weight.is_some() {
                // У DIN буквы сидят выше середины строки.
                data.tweak.y_offset_factor = 0.05;
            }
            f.font_data.insert(name.into(), Arc::new(data));
            if thick { &mut heavy } else { &mut normal }.insert(0, name.into());
        }
    }
    f.families.insert(FontFamily::Proportional, normal);
    f.families.insert(FontFamily::Name("bold".into()), heavy);
    ctx.set_fonts(f);
}

pub fn apply(ctx: &Context, dark: bool) {
    let th = if dark { GRAPHITE } else { ALUMINIUM };
    ctx.set_theme(if dark { Theme::Dark } else { Theme::Light });
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, font(12.0)),
            (TextStyle::Body, font(14.0)),
            (TextStyle::Button, font(14.0)),
            (TextStyle::Heading, bold(20.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.scroll = style::ScrollStyle::thin();
        s.interaction.selectable_labels = false;
        s.animation_time = 0.08;
        let v = &mut s.visuals;
        v.panel_fill = th.panel;
        v.window_fill = th.card;
        v.window_stroke = Stroke::new(1.0, th.line);
        v.window_corner_radius = 10.into();
        v.menu_corner_radius = 8.into();
        let shade = Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if dark { 110 } else { 45 }) };
        v.window_shadow = shade;
        v.popup_shadow = shade;
        v.extreme_bg_color = th.well;
        v.faint_bg_color = th.card;
        v.override_text_color = Some(th.text);
        v.selection.bg_fill = mix(th.key, th.text, 0.16);
        v.selection.stroke = Stroke::new(1.0, th.text);
        v.slider_trailing_fill = true;
        for (w, fill) in [
            (&mut v.widgets.noninteractive, th.card),
            (&mut v.widgets.inactive, th.key),
            (&mut v.widgets.hovered, mix(th.key, th.text, 0.08)),
            (&mut v.widgets.active, mix(th.key, th.text, 0.14)),
            (&mut v.widgets.open, mix(th.key, th.text, 0.08)),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::NONE;
            w.fg_stroke = Stroke::new(1.5, th.text);
            w.corner_radius = 5.into();
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, th.line);
    });
}


/// Кто выключил анимацию в самой Windows, не увидит её и здесь.
pub fn lively() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let mut on = windows::core::BOOL(1);
        let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), Default::default()) };
        ok.is_err() || on.as_bool()
    })
}

/// Пружина: ведёт число к цели, чуть перелетая её. Только для кнопок и ручек, не для нот.
pub fn spring(ctx: &Context, id: Id, goal: f32) -> f32 {
    const W: f32 = 34.0;
    const DAMP: f32 = 0.62;
    if !lively() {
        return goal;
    }
    let now = ctx.input(|i| i.time);
    let (mut x, mut v, at) = ctx.data(|d| d.get_temp::<(f32, f32, f64)>(id)).filter(|s| now - s.2 < 0.3).unwrap_or((goal, 0.0, now));
    let mut left = (now - at) as f32;
    while left > 0.0 {
        let dt = left.min(0.004);
        v += ((goal - x) * W * W - 2.0 * DAMP * W * v) * dt;
        x += v * dt;
        left -= dt;
    }
    if (x - goal).abs() < 0.002 && v.abs() < 0.05 {
        (x, v) = (goal, 0.0);
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, (x, v, now)));
    x
}

/// Системное окно выбора файла. В самопроверке его нет: оно встало бы посреди чужого экрана.
pub fn ask_file(f: impl FnOnce(rfd::FileDialog) -> Option<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    if crate::quiet() {
        println!("окно выбора файла");
        return None;
    }
    f(rfd::FileDialog::new())
}

/// Подсказка в нижней строке окна.
pub fn hint(r: &Response, text: impl AsRef<str>) {
    if r.hovered() || r.dragged() {
        let t: String = tr(text.as_ref()).into();
        r.ctx.data_mut(|d| d.insert_temp(Id::unique("hint"), t));
    }
}

/// Самопроверка запоминает, где на экране какая кнопка, чтобы нажимать их по имени.
pub static MARKS: AtomicBool = AtomicBool::new(false);

pub fn mark(ctx: &Context, name: &str, rect: Rect) {
    if MARKS.load(Relaxed) {
        ctx.data_mut(|d| d.get_temp_mut_or_default::<HashMap<String, Rect>>(Id::unique("marks")).insert(name.into(), rect));
    }
}

/// Цвет текста, который читается на заливке `bg`.
pub fn on(bg: Color32) -> Color32 {
    let l = 0.3 * bg.r() as f32 + 0.59 * bg.g() as f32 + 0.11 * bg.b() as f32;
    if l > 108.0 { INK } else { IVORY }
}

/// Ширина такого текста.
pub fn digits_w(p: &Painter, text: &str, f: FontId) -> f32 {
    let w = |s: String| p.layout_no_wrap(s, f.clone(), Color32::WHITE).size().x;
    let cell = w("0".into());
    text.chars().map(|ch| if ch.is_ascii_digit() { cell } else { w(ch.into()) }).sum()
}

/// Текст, в котором все цифры одной ширины: бегущие числа не дрожат.
pub fn digits(p: &Painter, at: Pos2, text: &str, f: FontId, color: Color32) -> f32 {
    let w = |s: String| p.layout_no_wrap(s, f.clone(), color).size().x;
    let cell = w("0".into());
    let mut x = at.x;
    for ch in text.chars() {
        let cw = w(ch.into());
        let step = if ch.is_ascii_digit() { cell } else { cw };
        p.text(pos2(x + (step - cw) * 0.5, at.y), Align2::LEFT_CENTER, ch, f.clone(), color);
        x += step;
    }
    x - at.x
}

// ---------- Кнопки ----------

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// Обычная клавиша.
    Key,
    /// Клавиша с лампой: включено или выключено.
    Lamp(bool),
    /// Клавиша, которая открывает список.
    Menu,
    /// Главное действие экрана.
    Main,
}

pub fn plate(ui: &Ui, th: &Th, rect: Rect, r: &Response, base: Color32, edge: Color32) {
    let f = if r.is_pointer_button_down_on() {
        mix(base, th.well, 0.25)
    } else if r.hovered() {
        mix(base, th.text, 0.07)
    } else {
        base
    };
    // Нажатая клавиша чуть утоплена и мягко возвращается.
    let down = spring(ui.ctx(), r.id.with("press"), r.is_pointer_button_down_on() as u8 as f32);
    ui.painter().rect(rect.shrink(down * 1.5), 5, f, Stroke::new(1.0, edge), StrokeKind::Inside);
    focus(ui, th, rect, r);
}

fn focus(ui: &Ui, th: &Th, rect: Rect, r: &Response) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), 7, Stroke::new(1.5, th.lamp), StrokeKind::Outside);
    }
}

pub const CTL: f32 = 28.0;

pub fn btn(ui: &mut Ui, th: &Th, text: &str, look: Look) -> Response {
    btn_raw(ui, th, tr(text), text, look)
}

/// Кнопка с текстом как есть, например именем плагина. `name` нужен самопроверке.
pub fn btn_raw(ui: &mut Ui, th: &Th, text: &str, name: &str, look: Look) -> Response {
    btn_h(ui, th, text, name, look, CTL)
}

/// Та же кнопка другой высоты, например для нижней строки окна.
pub fn btn_h(ui: &mut Ui, th: &Th, text: &str, name: &str, look: Look, h: f32) -> Response {
    let color = match look {
        Look::Main => th.panel,
        Look::Lamp(false) => th.dim,
        _ => th.text,
    };
    let g = ui.painter().layout_no_wrap(text.into(), font(13.5), color);
    let extra = match look {
        Look::Lamp(_) => 14.0,
        Look::Menu => 16.0,
        _ => 0.0,
    };
    let (rect, r) = ui.allocate_exact_size(vec2((g.size().x + 24.0 + extra).round(), h), Sense::click());
    let edge = if th.text.r() > 128 { mix(th.key, th.text, 0.1) } else { th.line };
    match look {
        Look::Main => plate(ui, th, rect, &r, th.text, th.text),
        _ => plate(ui, th, rect, &r, th.key, edge),
    }
    let mut x = rect.left() + 12.0;
    if let Look::Lamp(on_) = look {
        let l = Rect::from_center_size(pos2(x + 2.0, rect.center().y), vec2(4.0, 10.0));
        ui.painter().rect_filled(l, 1, if on_ { th.lamp } else { mix(th.key, th.text, 0.2) });
        x += 14.0;
    }
    if look == Look::Menu {
        caret(ui.painter(), pos2(rect.right() - 13.0, rect.center().y), th.mute);
    }
    ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, color);
    let on_ = matches!(look, Look::Lamp(true) | Look::Main);
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, on_, text));
    mark(ui.ctx(), name, rect);
    r
}

pub fn caret(p: &Painter, at: Pos2, color: Color32) {
    p.line(vec![at + vec2(-3.0, -1.5), at + vec2(0.0, 1.5), at + vec2(3.0, -1.5)], Stroke::new(1.4, color));
}

/// Ряд вариантов в одном углублении, выбран ровно один. Возвращает номер нажатого.
pub fn seg(ui: &mut Ui, th: &Th, now: usize, items: &[(&str, &str)]) -> Option<usize> {
    let ws: Vec<f32> = items.iter().map(|(n, _)| (ui.painter().layout_no_wrap(tr(n).into(), font(13.5), th.text).size().x + 20.0).max(28.0).round()).collect();
    let (rect, _) = ui.allocate_exact_size(vec2(ws.iter().sum::<f32>() + 4.0, CTL), Sense::hover());
    ui.painter().rect(rect, 6, th.well, Stroke::new(1.0, th.line), StrokeKind::Inside);
    let mut x = rect.left() + 2.0;
    let mut out = None;
    if now < ws.len() {
        // Выбранная клавиша переезжает на новое место.
        let id = ui.scope_id().with(("seg-plate", rect.left() as i32, items[0].0));
        let from = spring(ui.ctx(), id.with("x"), ws[..now].iter().sum::<f32>());
        let wide = spring(ui.ctx(), id.with("w"), ws[now]);
        let b = Rect::from_min_size(pos2(x + from, rect.top() + 2.0), vec2(wide.max(8.0), CTL - 4.0)).intersect(rect.shrink(2.0));
        ui.painter().rect(b, 4, th.key, Stroke::new(1.0, mix(th.key, th.text, 0.12)), StrokeKind::Inside);
    }
    for (i, ((name, tip), w)) in items.iter().zip(&ws).enumerate() {
        let b = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(*w, CTL - 4.0));
        x += w;
        let r = ui.interact(b, ui.scope_id().with(("seg", rect.left() as i32, i)), Sense::click());
        let color = if i == now || r.hovered() { th.text } else { th.mute };
        ui.painter().text(b.center(), Align2::CENTER_CENTER, tr(name), font(13.5), color);
        focus(ui, th, b, &r);
        r.widget_info(|| WidgetInfo::selected(Role::Button, true, i == now, *name));
        mark(ui.ctx(), name, b);
        hint(&r, tip);
        if r.clicked() {
            out = Some(i);
        }
    }
    out
}

/// Строка меню.
pub fn item(ui: &mut Ui, text: &str) -> bool {
    item_key(ui, text, "")
}

/// Строка меню с сочетанием клавиш справа.
pub fn item_key(ui: &mut Ui, text: &str, keys: &str) -> bool {
    item_raw(ui, tr(text), keys, text)
}

/// Строка меню с текстом как есть, например именем файла. `name` нужен самопроверке.
pub fn item_raw(ui: &mut Ui, text: &str, keys: &str, name: &str) -> bool {
    item_line(ui, text, keys, name).clicked()
}

/// Строка меню, под мышью она открывает вложенное меню.
pub fn item_more(ui: &mut Ui, text: &str) -> Response {
    item_line(ui, tr(text), "›", text)
}

fn item_line(ui: &mut Ui, text: &str, keys: &str, name: &str) -> Response {
    let dim = ui.visuals().text_color();
    let g = ui.painter().layout_no_wrap(text.into(), font(14.0), dim);
    let need = g.size().x + 20.0 + if keys.is_empty() { 0.0 } else { 72.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(need.max(ui.available_width()), 28.0), Sense::click());
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 4, ui.visuals().widgets.hovered.bg_fill);
    }
    ui.painter().galley(pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, dim);
    if !keys.is_empty() {
        ui.painter().text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, keys, font(12.0), alpha(dim, 0.55));
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::MenuItem, true, text));
    mark(ui.ctx(), name, r);
    resp
}

/// Строка списка с пояснением под названием.
pub fn item_about(ui: &mut Ui, th: &Th, text: &str, about: &str, icon: Option<Pic>) -> bool {
    row_about(ui, th, text, about, icon).clicked()
}

/// Строка списка звуков: рисунок, имя и тусклая подпись справа.
pub fn row(ui: &mut Ui, th: &Th, icon: Option<Pic>, text: &str, side: &str, chosen: bool) -> Response {
    row_h(ui, th, 28.0, icon, tr(text), text, side, chosen)
}

/// Та же строка другой высоты. `text` показывается как есть, `name` нужен самопроверке.
#[allow(clippy::too_many_arguments)]
pub fn row_h(ui: &mut Ui, th: &Th, h: f32, icon: Option<Pic>, text: &str, name: &str, side: &str, chosen: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    if chosen || hot {
        ui.painter().rect_filled(r, 4, if chosen { th.key } else { mix(th.card, th.key, 0.5) });
    }
    let ink = if chosen || hot { th.text } else { th.dim };
    let mut x = r.left() + 8.0;
    if let Some(k) = icon {
        pic(ui.painter(), k, pos2(x + 9.0, r.center().y), 8.0, ink);
        x += 28.0;
    }
    let p = ui.painter();
    // Пробел вместо подписи оставляет место под стрелку справа.
    let keep = if side == " " { 26.0 } else { 8.0 };
    let g = p.layout_no_wrap(fit(p, text, font(13.5), r.right() - x - keep), font(13.5), ink);
    let left = r.right() - x - g.size().x - 18.0;
    p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, ink);
    // Подпись показываем, только если она помещается целиком или почти целиком.
    if !side.is_empty() && left > 40.0 {
        p.text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, fit(p, side, font(11.5), left), font(11.5), th.mute);
    }
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, text));
    mark(ui.ctx(), name, r);
    resp
}

/// Выделяет весь текст поля: первая же цифра заменит старое число.
pub fn select_all(ui: &Ui, id: Id, s: &str) {
    let mut st = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    st.cursor.set_char_range(Some(text::CCursorRange::two(text::CCursor::new(0), text::CCursor::new(s.chars().count()))));
    st.store(ui.ctx(), id);
}

/// Подзаголовок внутри меню, на одной вертикали с его строками.
pub fn menu_head(ui: &mut Ui, th: &Th, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    ui.painter().text(r.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, tr(text), font(12.0), th.mute);
}

/// Строка выбора в меню: у выбранной слева янтарная метка.
pub fn choice(ui: &mut Ui, th: &Th, text: &str, chosen: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if chosen || resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 4, if chosen { th.key } else { mix(th.card, th.key, 0.5) });
    }
    if chosen {
        ui.painter().rect_filled(Rect::from_center_size(r.right_center() - vec2(12.0, 0.0), vec2(4.0, 10.0)), 1, th.lamp);
    }
    ui.painter().text(r.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, text, font(14.0), th.text);
    resp.widget_info(|| WidgetInfo::selected(Role::MenuItem, true, chosen, text));
    mark(ui.ctx(), text, r);
    resp.clicked()
}

pub fn row_about(ui: &mut Ui, th: &Th, text: &str, about: &str, icon: Option<Pic>) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 4, mix(th.key, th.text, 0.04));
    }
    let mut x = r.left() + 10.0;
    if let Some(k) = icon {
        pic(ui.painter(), k, pos2(x + 9.0, r.center().y), 9.0, th.dim);
        x += 32.0;
    }
    ui.painter().text(pos2(x, r.top() + 13.0), Align2::LEFT_CENTER, tr(text), font(14.0), th.text);
    ui.painter().text(pos2(x, r.top() + 30.0), Align2::LEFT_CENTER, fit(ui.painter(), tr(about), font(12.0), r.right() - x - 20.0), font(12.0), th.mute);
    resp.widget_info(|| WidgetInfo::labeled(Role::MenuItem, true, text));
    mark(ui.ctx(), text, r);
    resp
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Play,
    Stop,
    Rec,
    Undo,
    Redo,
    Plus,
    Minus,
    Cross,
    Beat,
    Help,
    Left,
    Right,
    Up,
    Down,
    Set,
    Full,
    // Инструменты пианоролла.
    Pencil,
    Brush,
    Frame,
    Knife,
    Slide,
    Mute,
    Eraser,
    /// Замороженная дорожка.
    Snow,
}

/// Все иконки: линия 1,5 точки, поле 16 точек. Залиты только знаки транспорта.
pub fn icon(p: &Painter, i: Icon, at: Pos2, color: Color32) {
    let st = Stroke::new(1.5, color);
    let line = |v: &[(f32, f32)]| {
        p.line(v.iter().map(|q| at + vec2(q.0, q.1)).collect(), st);
    };
    match i {
        Icon::Snow => {
            let st = Stroke::new(1.2, color);
            for k in 0..3 {
                let d = Vec2::angled(std::f32::consts::FRAC_PI_3 * k as f32 + std::f32::consts::FRAC_PI_6);
                p.line_segment([at - d * 5.5, at + d * 5.5], st);
                for s in [-1.0, 1.0] {
                    let (tip, n) = (at + d * 3.2 * s, d.rot90());
                    p.line_segment([tip, tip + (d * s + n) * 1.7], st);
                    p.line_segment([tip, tip + (d * s - n) * 1.7], st);
                }
            }
        }
        Icon::Play => {
            p.add(Shape::convex_polygon(vec![at + vec2(-4.0, -6.0), at + vec2(6.5, 0.0), at + vec2(-4.0, 6.0)], color, Stroke::NONE));
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_center_size(at, Vec2::splat(10.0)), 1, color);
        }
        Icon::Rec => {
            p.circle_filled(at, 5.0, color);
        }
        Icon::Undo | Icon::Redo => {
            let m = if i == Icon::Undo { 1.0 } else { -1.0 };
            line(&[(-2.0 * m, -6.0), (-5.5 * m, -2.5), (-2.0 * m, 1.0)]);
            let mut v = vec![(-5.5 * m, -2.5), (2.0 * m, -2.5)];
            v.extend((0..=8).map(|k| {
                let a = (-0.25 + 0.5 * k as f32 / 8.0) * std::f32::consts::TAU;
                ((2.0 + a.cos() * 3.6) * m, 1.1 + a.sin() * 3.6)
            }));
            v.push((-1.5 * m, 4.7));
            line(&v);
        }
        Icon::Plus => {
            line(&[(-5.0, 0.0), (5.0, 0.0)]);
            line(&[(0.0, -5.0), (0.0, 5.0)]);
        }
        Icon::Minus => line(&[(-5.0, 0.0), (5.0, 0.0)]),
        Icon::Cross => {
            line(&[(-4.0, -4.0), (4.0, 4.0)]);
            line(&[(4.0, -4.0), (-4.0, 4.0)]);
        }
        Icon::Beat => {
            line(&[(-5.0, 6.0), (-2.5, -6.0), (2.5, -6.0), (5.0, 6.0), (-5.0, 6.0)]);
            line(&[(0.0, 3.0), (5.0, -5.0)]);
        }
        Icon::Help => {
            p.text(at, Align2::CENTER_CENTER, "?", font(16.0), color);
        }
        Icon::Left => line(&[(1.8, -4.0), (-2.2, 0.0), (1.8, 4.0)]),
        Icon::Right => line(&[(-1.8, -4.0), (2.2, 0.0), (-1.8, 4.0)]),
        Icon::Up => line(&[(-4.0, 1.8), (0.0, -2.2), (4.0, 1.8)]),
        Icon::Down => line(&[(-4.0, -1.8), (0.0, 2.2), (4.0, -1.8)]),
        Icon::Full => {
            line(&[(1.0, -5.0), (5.0, -5.0), (5.0, -1.0)]);
            line(&[(-1.0, 5.0), (-5.0, 5.0), (-5.0, 1.0)]);
            line(&[(5.0, -5.0), (1.0, -1.0)]);
            line(&[(-5.0, 5.0), (-1.0, 1.0)]);
        }
        Icon::Pencil => {
            line(&[(-5.5, 5.5), (-4.5, 2.0), (3.0, -5.5), (5.5, -3.0), (-2.0, 4.5), (-5.5, 5.5)]);
            line(&[(1.0, -3.5), (3.5, -1.0)]);
        }
        Icon::Brush => {
            line(&[(5.5, -5.5), (-0.5, 0.0)]);
            line(&[(-0.8, -0.4), (0.8, 1.3), (-1.0, 4.8), (-5.5, 5.5), (-4.2, 1.2), (-0.8, -0.4)]);
        }
        Icon::Frame => {
            for (x, y) in [(-5.5, -4.5), (5.5, -4.5), (5.5, 4.5), (-5.5, 4.5)] {
                let (sx, sy) = (-f32::signum(x), -f32::signum(y));
                line(&[(x + 3.5 * sx, y), (x, y), (x, y + 3.0 * sy)]);
            }
        }
        Icon::Knife => {
            line(&[(-5.5, 5.5), (-1.5, 1.5)]);
            line(&[(-2.6, 0.4), (3.5, -5.8), (5.2, -3.0), (-0.4, 2.6), (-2.6, 0.4)]);
        }
        // Нота, из неё плавная дуга к ноте выше.
        Icon::Slide => {
            line(&[(-6.0, 4.0), (-2.5, 4.0), (-0.8, 3.2), (0.0, 1.5), (0.0, -1.5), (0.8, -3.2), (2.5, -4.0), (6.0, -4.0)]);
        }
        Icon::Mute => {
            line(&[(-6.0, -2.0), (-3.5, -2.0), (-0.5, -5.0), (-0.5, 5.0), (-3.5, 2.0), (-6.0, 2.0), (-6.0, -2.0)]);
            line(&[(2.5, -2.2), (6.0, 2.2)]);
            line(&[(6.0, -2.2), (2.5, 2.2)]);
        }
        Icon::Eraser => {
            line(&[(-5.8, 1.5), (1.2, -5.5), (5.8, -1.0), (-0.5, 5.2), (-2.4, 5.2), (-5.8, 1.5)]);
            line(&[(-2.4, -2.0), (2.4, 2.5)]);
        }
        Icon::Set => {
            for (y, x) in [(-4.0, 2.0), (4.0, -2.0)] {
                line(&[(-6.5, y), (x - 2.2, y)]);
                line(&[(x + 2.2, y), (6.5, y)]);
                p.circle_stroke(at + vec2(x, y), 2.2, st);
            }
        }
    }
}

/// Кнопка-иконка без корпуса: корпус появляется под мышью.
pub fn icon_btn(ui: &mut Ui, th: &Th, i: Icon, size: f32, active: bool, name: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if r.hovered() || active {
        ui.painter().rect_filled(rect, 5, if active { mix(th.key, th.text, 0.06) } else { th.key });
    }
    focus(ui, th, rect, &r);
    icon(ui.painter(), i, rect.center(), if r.hovered() || active { th.text } else { th.dim });
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, active, name));
    mark(ui.ctx(), name, rect);
    hint(&r, name);
    r
}

/// Клавиша транспорта: корпус пульта, знак в центре. `lit` зажигает знак цветом.
pub fn transport(ui: &mut Ui, th: &Th, i: Icon, w: f32, lit: Option<Color32>, name: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    let edge = if th.text.r() > 128 { mix(th.key, th.text, 0.12) } else { th.line };
    plate(ui, th, rect, &r, if lit.is_some() { mix(th.key, th.well, 0.45) } else { th.key }, edge);
    icon(ui.painter(), i, rect.center(), lit.unwrap_or(th.text));
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, lit.is_some(), name));
    mark(ui.ctx(), name, rect);
    hint(&r, name);
    r
}

/// Маленькая клавиша внутри дорожки: «M», «S» и подобные.
#[allow(clippy::too_many_arguments)]
pub fn mini(ui: &mut Ui, th: &Th, rect: Rect, id: Id, text: &str, lit: Option<Color32>, tip: &str) -> bool {
    let r = ui.interact(rect, id, Sense::click());
    let edge = if th.text.r() > 128 { mix(th.key, th.text, 0.1) } else { th.line };
    match lit {
        Some(f) => {
            ui.painter().rect_filled(rect, 4, f);
        }
        None => {
            ui.painter().rect(rect, 4, if r.hovered() { th.key } else { mix(th.card, th.key, 0.5) }, Stroke::new(1.0, edge), StrokeKind::Inside);
        }
    }
    let ink = lit.map_or(if r.hovered() { th.text } else { th.dim }, on);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, tr(text), font(12.0), ink);
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, lit.is_some(), tip));
    hint(&r, tip);
    r.clicked()
}

fn bar_widths(p: &Painter, names: &[&str]) -> Vec<f32> {
    names.iter().map(|s| p.layout_no_wrap(tr(s).into(), font(12.5), Color32::WHITE).size().x + 20.0).collect()
}

/// Где встанет полоска действий: над выделенным, а если там тесно, то под ним.
/// С `low` сначала пробуем место под ним.
pub fn bar_place(p: &Painter, around: Rect, field: Rect, names: &[&str], low: bool) -> Option<Rect> {
    if !around.intersects(field) {
        return None;
    }
    let size = vec2(bar_widths(p, names).iter().sum::<f32>() + 4.0, 30.0);
    let (up, down) = (around.top() - size.y - 8.0, around.bottom() + 8.0);
    let (high, deep) = (up >= field.top() + 4.0, down + size.y <= field.bottom() - 4.0);
    let y = if high && !(low && deep) {
        up
    } else if deep {
        down
    } else {
        field.top() + 4.0
    };
    let x = around.left().max(field.left() + 4.0).min(field.right() - size.x - 4.0).max(field.left());
    Some(Rect::from_min_size(pos2(x, y), size))
}

/// Полоска действий прямо у выделенного. Возвращает номер нажатой кнопки.
pub fn action_bar(ui: &mut Ui, th: &Th, at: Rect, names: &[&str], tips: &[&str]) -> Option<usize> {
    let p = ui.painter().clone();
    p.rect(at, 6, th.card, Stroke::new(1.0, mix(th.line, th.text, 0.3)), StrokeKind::Outside);
    let mut x = at.left() + 2.0;
    let mut hit = None;
    for (k, w) in bar_widths(&p, names).into_iter().enumerate() {
        let b = Rect::from_min_size(pos2(x, at.top() + 2.0), vec2(w, at.height() - 4.0));
        let r = ui.interact(b, ui.scope_id().with(("act", k)), Sense::click());
        if r.hovered() {
            p.rect_filled(b, 4, th.key);
            ui.ctx().set_cursor_icon(CursorIcon::Default);
        }
        p.text(b.center(), Align2::CENTER_CENTER, tr(names[k]), font(12.5), th.text);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, names[k]));
        mark(ui.ctx(), &format!("bar {}", names[k]), b);
        hint(&r, tips[k]);
        if r.clicked() {
            hit = Some(k);
        }
        x += w;
    }
    hit
}

/// Табличка дорожки или паттерна: пластина с цветной меткой слева.
pub fn plaque(p: &Painter, th: &Th, rect: Rect, color: Color32, chosen: bool, hot: bool) {
    let f = if chosen { th.key } else if hot { mix(th.card, th.key, 0.4) } else { th.card };
    p.rect(rect, 5, f, Stroke::new(1.0, if chosen { mix(th.key, th.text, 0.16) } else { th.line }), StrokeKind::Inside);
    p.rect_filled(Rect::from_min_max(rect.left_top() + vec2(5.0, 6.0), rect.left_bottom() + vec2(8.0, -6.0)), 1, color);
}

/// Маленький колпачок для узких полос.
pub fn slim_cap(p: &Painter, at: Pos2, hot: bool) {
    let b = Rect::from_center_size(at, vec2(20.0, 22.0));
    let body = if hot { c(84, 84, 89) } else { c(66, 66, 70) };
    p.rect_filled(b.translate(vec2(0.0, 1.5)), 3, Color32::from_black_alpha(100));
    p.rect(b, 3, body, Stroke::new(1.0, mix(body, Color32::WHITE, 0.16)), StrokeKind::Inside);
    p.hline(b.x_range().shrink(2.0), at.y, Stroke::new(2.0, IVORY));
}

/// Колпачок фейдера: тёмный брусок с риской посередине.
pub fn fader_cap(p: &Painter, at: Pos2, hot: bool) {
    let b = Rect::from_center_size(at, vec2(26.0, 32.0));
    let body = if hot { c(84, 84, 89) } else { c(66, 66, 70) };
    p.rect_filled(b.translate(vec2(0.0, 2.0)).expand(0.5), 4, Color32::from_black_alpha(110));
    p.rect(b, 3, body, Stroke::new(1.0, mix(body, Color32::WHITE, 0.16)), StrokeKind::Inside);
    for d in [-10.0, -6.0, 6.0, 10.0] {
        p.hline(b.x_range().shrink(5.0), at.y + d, Stroke::new(1.0, c(44, 44, 47)));
    }
    p.hline(b.x_range().shrink(2.0), at.y, Stroke::new(2.0, IVORY));
}

/// Рисунок инструмента.
pub fn pic(p: &Painter, k: Pic, at: Pos2, s: f32, color: Color32) {
    let st = Stroke::new(1.4, color);
    let pt = |x: f32, y: f32| at + vec2(x, y) * s;
    let line = |v: &[(f32, f32)]| {
        p.line(v.iter().map(|q| pt(q.0, q.1)).collect(), st);
    };
    // Корпус струнного инструмента: правая половина контура и её отражение.
    let body = |v: &[(f32, f32)]| {
        p.add(Shape::closed_line(v.iter().map(|q| pt(q.0, q.1)).chain(v.iter().rev().map(|q| pt(-q.0, q.1))).collect(), st));
    };
    match k {
        Pic::Drum => {
            p.add(Shape::ellipse_stroke(pt(0.0, -0.3), vec2(0.8, 0.32) * s, st));
            p.line(vec![pt(-0.8, -0.3), pt(-0.8, 0.45), pt(-0.4, 0.7), pt(0.4, 0.7), pt(0.8, 0.45), pt(0.8, -0.3)], st);
        }
        Pic::Synth => line(&[(-0.85, 0.45), (-0.3, -0.5), (-0.3, 0.45), (0.27, -0.5), (0.27, 0.45), (0.85, -0.5)]),
        Pic::Piano => {
            p.rect_stroke(Rect::from_center_size(at, vec2(1.6, 1.3) * s), 1, st, StrokeKind::Middle);
            for x in [-0.27, 0.27] {
                p.line_segment([pt(x, -0.65), pt(x, 0.65)], Stroke::new(1.0, color));
                p.rect_filled(Rect::from_center_size(pt(x, -0.28), vec2(0.26, 0.72) * s), 0, color);
            }
        }
        Pic::Keys => {
            p.rect_stroke(Rect::from_min_max(pt(-0.9, -0.5), pt(0.9, 0.1)), 1, st, StrokeKind::Middle);
            for x in [-0.45, 0.0, 0.45] {
                p.line_segment([pt(x, -0.2), pt(x, 0.1)], Stroke::new(1.0, color));
            }
            line(&[(-0.55, 0.1), (-0.75, 0.8)]);
            line(&[(0.55, 0.1), (0.75, 0.8)]);
        }
        Pic::Guitar => {
            body(&[(0.0, -0.1), (0.3, -0.05), (0.33, 0.15), (0.24, 0.3), (0.46, 0.52), (0.38, 0.85), (0.0, 0.95)]);
            line(&[(0.0, -0.1), (0.0, -0.95)]);
            line(&[(-0.2, -0.95), (0.2, -0.95)]);
            p.circle_filled(pt(0.0, 0.42), 1.4, color);
        }
        Pic::Strings => {
            body(&[(0.0, -0.45), (0.3, -0.35), (0.3, -0.05), (0.18, 0.12), (0.4, 0.35), (0.36, 0.75), (0.0, 0.85)]);
            line(&[(0.0, -0.45), (0.0, -0.95)]);
            line(&[(-0.85, 0.85), (0.85, -0.6)]);
        }
        Pic::Bass => {
            // Басовый ключ.
            line(&[(-0.6, -0.1), (-0.62, -0.45), (-0.3, -0.75), (0.05, -0.72), (0.32, -0.42), (0.3, 0.0), (0.05, 0.4), (-0.6, 0.8)]);
            p.circle_filled(pt(-0.45, -0.15), 1.6, color);
            p.circle_filled(pt(0.68, -0.42), 1.3, color);
            p.circle_filled(pt(0.68, 0.02), 1.3, color);
        }
        Pic::Brass => {
            line(&[(-0.95, 0.0), (0.4, 0.0), (0.9, -0.5), (0.9, 0.5), (0.4, 0.0)]);
            line(&[(-0.5, 0.0), (-0.5, 0.42), (0.2, 0.42), (0.2, 0.0)]);
            for x in [-0.4, -0.15, 0.1] {
                line(&[(x, 0.0), (x, -0.4)]);
            }
        }
        Pic::Sax => {
            line(&[(-0.8, -0.6), (-0.45, -0.85), (-0.2, -0.7), (-0.15, 0.4), (0.05, 0.75), (0.35, 0.75), (0.55, 0.45), (0.55, -0.05)]);
            line(&[(0.25, -0.1), (0.85, -0.1)]);
            for y in [-0.3, 0.0, 0.3] {
                p.circle_filled(pt(0.06, y), 1.1, color);
            }
        }
        Pic::Wind => {
            line(&[(-0.9, 0.65), (0.65, -0.9), (0.9, -0.65), (-0.65, 0.9), (-0.9, 0.65)]);
            for k in [-0.35, 0.0, 0.35] {
                p.circle_filled(pt(k, -k), 1.1, color);
            }
        }
        Pic::Bells => {
            for (x, h) in [(-0.66, 0.8), (-0.22, 0.62), (0.22, 0.44), (0.66, 0.28)] {
                p.rect_stroke(Rect::from_center_size(pt(x, 0.0), vec2(0.26, h * 2.0) * s), 1, Stroke::new(1.2, color), StrokeKind::Middle);
            }
        }
        Pic::Organ => {
            for (x, h) in [(-0.66, 0.1), (-0.22, 0.4), (0.22, 0.7), (0.66, 0.4)] {
                p.line_segment([pt(x, 0.7), pt(x, -h)], Stroke::new(2.0, color));
            }
        }
        Pic::Voice => {
            for (x, y) in [(-0.45, 0.0), (0.45, 0.0)] {
                p.circle_stroke(pt(x, y - 0.35), s * 0.24, st);
                p.line(vec![pt(x - 0.38, y + 0.6), pt(x - 0.24, y + 0.2), pt(x + 0.24, y + 0.2), pt(x + 0.38, y + 0.6)], st);
            }
        }
        Pic::Pads => {
            for (x, y) in [(-0.42, -0.42), (0.42, -0.42), (-0.42, 0.42), (0.42, 0.42)] {
                let b = Rect::from_center_size(pt(x, y), vec2(0.6, 0.6) * s);
                if x > 0.0 && y < 0.0 { p.rect_filled(b, 1, color) } else { p.rect_stroke(b, 1, Stroke::new(1.2, color), StrokeKind::Middle) };
            }
        }
        Pic::File => {
            for (i, h) in [0.2f32, 0.5, 0.75, 0.35, 0.6, 0.25].iter().enumerate() {
                let x = i as f32 * 0.3 - 0.75;
                p.line_segment([pt(x, -h), pt(x, *h)], st);
            }
        }
        // Вилка с проводом.
        Pic::Plug => {
            line(&[(-0.5, -0.2), (0.5, -0.2), (0.5, 0.15), (0.25, 0.45), (-0.25, 0.45), (-0.5, 0.15), (-0.5, -0.2)]);
            line(&[(-0.25, -0.2), (-0.25, -0.75)]);
            line(&[(0.25, -0.2), (0.25, -0.75)]);
            line(&[(0.0, 0.45), (0.0, 0.9)]);
        }
    }
}

// ---------- Ручка ----------

pub struct Knob {
    pub r: Response,
    /// Пользователь выбрал «Automate».
    pub automate: bool,
}

pub const KNOB_W: f32 = 82.0;

/// Колпачок ручки с риской и насечками. `zero` и `now` в долях хода.
pub fn cap(p: &Painter, th: &Th, at: Pos2, rad: f32, now: f32, zero: f32, ticks: usize, hot: bool) {
    let dir = |k: f32| {
        let a = (0.375 + 0.75 * k) * std::f32::consts::TAU;
        vec2(a.cos(), a.sin())
    };
    let (lo, hi) = (now.min(zero) - 1e-3, now.max(zero) + 1e-3);
    for i in 0..ticks {
        let k = i as f32 / (ticks - 1) as f32;
        let d = dir(k);
        // Насечки до текущего значения светлее, как подсвеченная шкала.
        let lit = k >= lo && k <= hi;
        let long = i == 0 || i + 1 == ticks || (k - zero).abs() < 1e-3;
        let st = Stroke::new(if lit { 1.5 } else { 1.0 }, if lit { th.text } else { alpha(th.mute, 0.6) });
        p.line_segment([at + d * (rad * if long { 0.78 } else { 0.84 }), at + d * rad], st);
    }
    let r = rad * 0.68;
    let dark = th.text.r() > 128;
    p.circle_filled(at + vec2(0.0, 1.5), r + 0.5, Color32::from_black_alpha(if dark { 120 } else { 50 }));
    let body = if dark { mix(th.key, th.text, if hot { 0.12 } else { 0.05 }) } else if hot { c(70, 70, 74) } else { c(54, 54, 57) };
    p.circle_filled(at, r, body);
    p.circle_stroke(at, r - 0.5, Stroke::new(1.0, mix(body, Color32::WHITE, 0.14)));
    let d = dir(now);
    p.line_segment([at + d * (r * 0.3), at + d * (r - 2.0)], Stroke::new(2.0, IVORY));
}

/// Крошечная ручка без подписи: дуга показывает положение. `v` и `def` от 0 до 1.
pub fn tiny(ui: &mut Ui, th: &Th, id: Id, at: Pos2, rad: f32, v: &mut f32, zero: f32, def: f32) -> Response {
    let r = ui.interact(Rect::from_center_size(at, Vec2::splat(rad * 2.0 + 2.0)), id, Sense::click_and_drag());
    if r.dragged_by(PointerButton::Primary) {
        let m = r.drag_delta();
        let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
        let raw = (ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(*v) + (m.x * 0.35 - m.y) / 120.0 * fine).clamp(0.0, 1.0);
        ui.data_mut(|d| d.insert_temp(id, raw));
        // У середины есть зарубка, чтобы центр легко находился.
        *v = if zero > 0.0 && (raw - zero).abs() < 0.03 { zero } else { raw };
    } else {
        ui.data_mut(|d| d.remove::<f32>(id));
    }
    if r.double_clicked() {
        *v = def;
    }
    let hot = r.hovered() || r.dragged();
    if hot {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
    }
    let p = ui.painter();
    let dir = |k: f32| {
        let a = (k - 0.5) * 4.7;
        vec2(a.sin(), -a.cos())
    };
    let arc = |a: f32, b: f32, st: Stroke| {
        let n = 2 + ((b - a).abs() * 18.0) as usize;
        p.line((0..=n).map(|i| at + dir(a + (b - a) * i as f32 / n as f32) * (rad - 1.0)).collect(), st);
    };
    arc(0.0, 1.0, Stroke::new(1.5, mix(th.key, th.text, 0.1)));
    if (*v - zero).abs() > 0.004 {
        arc(zero, *v, Stroke::new(1.5, th.text));
    }
    let dark = th.text.r() > 128;
    p.circle_filled(at, rad - 3.5, if dark { mix(th.key, th.text, if hot { 0.2 } else { 0.08 }) } else { c(58, 58, 61) });
    p.line_segment([at + dir(*v) * 1.0, at + dir(*v) * (rad - 4.5)], Stroke::new(1.5, IVORY));
    r
}

/// Ручка с подписью и значением. Тянуть вверх или вниз, двойной щелчок возвращает как было.
pub fn knob(ui: &mut Ui, th: &Th, d: &PDef, v: &mut f32) -> Knob {
    knob_of(ui, th, d, v, KNOB_W, 48.0)
}

/// Ширина тесной ручки в режиме Advanced.
pub const SMALL_W: f32 = 56.0;

pub fn knob_small(ui: &mut Ui, th: &Th, d: &PDef, v: &mut f32) -> Knob {
    knob_of(ui, th, d, v, SMALL_W, 32.0)
}

fn knob_of(ui: &mut Ui, th: &Th, d: &PDef, v: &mut f32, width: f32, size: f32) -> Knob {
    let small = size < 40.0;
    let (gap, f1, f2) = if small { ((8.0, 21.0, 32.0), 10.5, 11.5) } else { ((10.0, 26.0, 38.0), 12.0, 12.5) };
    let (rect, mut r) = ui.allocate_exact_size(vec2(width, size + gap.2), Sense::click_and_drag());
    let at = pos2(rect.center().x, rect.top() + size * 0.5 + 2.0);
    let stepped = matches!(d.unit, Unit::Choice(_) | Unit::Int | Unit::Semi);
    // Дробное положение хранится отдельно, иначе ручки с целыми шагами не сдвинуть.
    let id = r.id.with("n");
    let mut n = ui.data(|m| m.get_temp::<f32>(id)).filter(|_| r.dragged()).unwrap_or(d.norm(*v));
    if r.dragged_by(PointerButton::Primary) {
        let m = r.drag_delta();
        let fine = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
        n = (n + (m.x * 0.35 - m.y) / 170.0 * fine).clamp(0.0, 1.0);
        ui.data_mut(|m| m.insert_temp(id, n));
        *v = d.denorm(n);
        r.mark_changed();
    }
    if r.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        let s = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta).y);
        if s != 0.0 && !stepped {
            *v = d.denorm(d.norm(*v) + s / 1400.0);
            r.mark_changed();
        }
    }
    if let (Unit::Choice(list), true) = (d.unit, r.clicked()) {
        // Щелчок по ручке с выбором листает варианты.
        *v = if *v + 1.0 >= list.len() as f32 { 0.0 } else { v.round() + 1.0 };
        r.mark_changed();
    }
    if r.double_clicked() && !matches!(d.unit, Unit::Choice(_)) {
        *v = d.def;
        r.mark_changed();
    }
    let p = ui.painter();
    let zero = if d.min < 0.0 && d.max > 0.0 { d.norm(0.0) } else { 0.0 };
    let ticks = if let Unit::Choice(l) = d.unit { l.len().max(2) } else { 11 };
    // Под рукой ручка идёт точно за мышью, а сброс, отмена и другой звук поворачивают её плавно.
    let turn = r.id.with("turn");
    let shown = if r.dragged() {
        ui.data_mut(|m| m.insert_temp(turn, (d.norm(*v), 0.0f32, ui.input(|i| i.time))));
        d.norm(*v)
    } else {
        spring(ui.ctx(), turn, d.norm(*v)).clamp(0.0, 1.0)
    };
    cap(p, th, at, size * 0.5 - 1.0, shown, zero, ticks, r.hovered() || r.dragged());
    // Длинное имя у тесной ручки набирается чуть мельче, прежде чем его обрезать.
    let long = p.layout_no_wrap(tr(d.name).into(), font(f1), th.mute).size().x > width - 4.0;
    let f1 = if small && long { f1 - 1.0 } else { f1 };
    let name = fit(p, tr(d.name), font(f1), width - if small { 1.0 } else { 4.0 });
    p.text(pos2(at.x, rect.top() + size + gap.0), Align2::CENTER_CENTER, name, font(f1), th.mute);
    let now = fit(p, &d.show(*v), font(f2), width - 2.0);
    p.text(pos2(at.x, rect.top() + size + gap.1), Align2::CENTER_CENTER, now, font(f2), th.text);
    r.widget_info(|| WidgetInfo::slider(true, *v as f64, d.name));
    mark(ui.ctx(), d.name, rect);
    hint(&r, t!("{}. Drag up or down, double-click to reset", tr(d.hint)));
    let mut automate = false;
    r.context_menu(|ui| {
        if let Unit::Choice(list) = d.unit {
            for (i, s) in list.iter().enumerate() {
                if ui.selectable_label(v.round() as usize == i, tr(s)).clicked() {
                    *v = i as f32;
                    ui.close();
                }
            }
            ui.separator();
        }
        if item(ui, "Automate") {
            automate = true;
            ui.close();
        }
        if item(ui, "Reset to default") {
            *v = d.def;
            ui.close();
        }
    });
    Knob { r, automate }
}

// ---------- Индикаторы ----------

/// Столбик уровня из сегментов: серый, у верхней границы янтарный, при перегрузе красный.
pub fn ladder(p: &Painter, th: &Th, r: Rect, level: f32) {
    let n = (r.height() / 4.0) as usize;
    let lit = (level.min(1.0).sqrt() * n as f32).round() as usize;
    for i in 0..n {
        let k = (i + 1) as f32 / n as f32;
        let y = r.bottom() - (i + 1) as f32 * 4.0;
        let on_ = if k > 0.985 { th.bad } else if k > 0.84 { th.lamp } else { mix(th.key, th.text, 0.62) };
        let off = mix(th.well, th.key, 0.55);
        p.rect_filled(Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 3.0)), 0, if i < lit { on_ } else { off });
    }
}

/// Стрелочный индикатор громкости. Шкала настоящая: деления стоят по напряжению, а не через равные шаги.
pub fn vu(p: &Painter, r: Rect, needle: f32, hot: bool, big: bool) {
    let paper = [c(233, 224, 203), c(214, 199, 166)];
    p.rect_filled(r.expand(2.0), 5, c(10, 10, 11));
    // Лампа светит снизу, поэтому низ шкалы теплее.
    let mut m = Mesh::default();
    for (y, col) in [(r.top(), paper[0]), (r.bottom(), paper[1])] {
        m.colored_vertex(pos2(r.left(), y), col);
        m.colored_vertex(pos2(r.right(), y), col);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 2, 3);
    p.add(m);
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    let ink = c(38, 34, 28);
    let red = c(176, 48, 34);
    // Ось стрелки ниже окошка, поэтому дуга пологая.
    let axis = pos2(r.center().x, r.bottom() + r.height() * 0.42);
    let rad = r.height() * if big { 1.12 } else { 1.14 };
    let half = ((r.width() * if big { 0.4 } else { 0.38 }) / rad).min(0.95).asin();
    let dir = |k: f32| {
        let a = -half + 2.0 * half * k;
        vec2(a.sin(), -a.cos())
    };
    let place = |db: f32| 10f32.powf((db - 3.0) / 20.0);
    let arc = |a: f32, b: f32, w: f32, color: Color32| {
        p.line((0..=20).map(|i| axis + dir(a + (b - a) * i as f32 / 20.0) * rad).collect(), Stroke::new(w, color));
    };
    arc(place(-20.0), place(0.0), 1.0, ink);
    arc(place(0.0), 1.0, if big { 3.0 } else { 2.0 }, red);
    let marks: &[(f32, &str)] = &[(-20.0, "20"), (-10.0, "10"), (-7.0, "7"), (-5.0, "5"), (-3.0, "3"), (-2.0, ""), (-1.0, "1"), (0.0, "0"), (1.0, ""), (2.0, ""), (3.0, "3")];
    for (db, name) in marks {
        let d = dir(place(*db));
        let color = if *db > 0.0 { red } else { ink };
        let len = if name.is_empty() { 0.045 } else { 0.08 };
        p.line_segment([axis + d * rad, axis + d * rad * (1.0 + len)], Stroke::new(1.0, color));
        let show = if big { !name.is_empty() } else { matches!(*db as i32, -20 | -10 | -5 | 0 | 3) };
        if show {
            p.text(axis + d * rad * if big { 1.15 } else { 1.17 }, Align2::CENTER_CENTER, name, font(if big { 10.5 } else { 8.0 }), color);
        }
    }
    if big {
        p.text(pos2(r.center().x, r.bottom() - r.height() * 0.24), Align2::CENTER_CENTER, "VU", bold(15.0), ink);
    }
    let lamp = pos2(r.right() - if big { 12.0 } else { 7.0 }, r.bottom() - if big { 12.0 } else { 7.0 });
    p.circle_filled(lamp, if big { 3.5 } else { 2.2 }, if hot { red } else { alpha(ink, 0.25) });
    let d = dir((needle * 1.0).clamp(-0.02, 1.06));
    p.line_segment([axis + d * rad * 0.2 + vec2(1.5, 1.5), axis + d * rad * 1.05 + vec2(1.5, 1.5)], Stroke::new(1.5, alpha(ink, 0.18)));
    p.line_segment([axis + d * rad * 0.2, axis + d * rad * 1.05], Stroke::new(1.2, c(20, 18, 15)));
    p.rect_stroke(r, 0, Stroke::new(1.0, alpha(ink, 0.35)), StrokeKind::Inside);
}

// ---------- Мелочи ----------

/// Модуль: пластина с тонкой кромкой.
pub fn card(th: &Th) -> Frame {
    Frame::new().fill(th.card).stroke(Stroke::new(1.0, th.line)).corner_radius(8).inner_margin(Margin::symmetric(12, 10))
}

pub fn label(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.label(RichText::new(tr(text)).font(font(size)).color(color));
}

pub fn title(ui: &mut Ui, text: &str, size: f32) {
    ui.label(RichText::new(tr(text)).font(bold(size)));
}

/// Обрезает текст под ширину.
pub fn fit(p: &Painter, text: &str, f: FontId, w: f32) -> String {
    let wide = |s: &str| p.layout_no_wrap(s.into(), f.clone(), Color32::WHITE).size().x;
    if wide(text) <= w {
        return text.into();
    }
    let mut s: String = text.into();
    while s.pop().is_some() {
        let t = format!("{}…", s.trim_end());
        if wide(&t) <= w {
            return t;
        }
    }
    String::new()
}

/// Знак программы: шкала и стрелка. Рисуется в квадрате со стороной `s`.
pub fn logo(p: &Painter, r: Rect, th: &Th) {
    let axis = pos2(r.center().x, r.bottom() - r.height() * 0.12);
    let rad = r.height() * 0.74;
    let dir = |k: f32| {
        let a = (k - 0.5) * 2.0;
        vec2(a.sin(), -a.cos())
    };
    for i in 0..5 {
        let d = dir(i as f32 / 4.0);
        p.line_segment([axis + d * rad * 0.8, axis + d * rad], Stroke::new(1.6, th.text));
    }
    p.line_segment([axis, axis + dir(0.66) * rad * 0.98], Stroke::new(1.8, th.lamp));
    p.circle_filled(axis, 2.2, th.text);
}
