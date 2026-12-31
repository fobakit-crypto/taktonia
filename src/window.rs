//! Окно, в котором плагин рисует себя сам.
use std::cell::Cell;
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, w};

use crate::host::wake;
use crate::plug::Plug;
use crate::vst3::*;

/// То, что видит плагин. Он может помнить об этом объекте дольше, чем живёт окно, поэтому объект не удаляется.
#[repr(C)]
struct Stage {
    v: &'static FrameV,
    hwnd: Cell<HWND>,
    view: Cell<Ptr>,
    closed: Cell<bool>,
    /// Размер меняем мы сами: отвечать на это сообщением плагину не надо.
    busy: Cell<bool>,
}

static FRAME_V: FrameV = FrameV { base: UnknownV { query: frame_query, add: stay, release: stay }, resize: frame_resize };

unsafe extern "system" fn stay(_: Ptr) -> u32 {
    1
}

unsafe extern "system" fn frame_query(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe {
        if id.is_null() || out.is_null() {
            return BAD_ARGUMENT;
        }
        let yes = *id == UNKNOWN || *id == FRAME;
        *out = if yes { p } else { std::ptr::null_mut() };
        if yes { OK } else { NO_INTERFACE }
    }
}

/// Плагин просит другой размер окна.
unsafe extern "system" fn frame_resize(p: Ptr, view: Ptr, r: *mut Rect) -> i32 {
    unsafe {
        let s = &*(p as *const Stage);
        if r.is_null() || view.is_null() || s.hwnd.get().is_invalid() {
            return BAD_ARGUMENT;
        }
        if s.busy.get() {
            return OK;
        }
        let mut want = *r;
        s.fit(want.right - want.left, want.bottom - want.top);
        let v = &**(view as *const *const ViewV);
        (v.on_size)(view, &mut want);
        OK
    }
}

impl Stage {
    /// Подгоняет окно так, чтобы внутри осталось ровно столько места.
    fn fit(&self, w: i32, h: i32) {
        let hwnd = self.hwnd.get();
        unsafe {
            let mut r = RECT { left: 0, top: 0, right: w.clamp(32, 8000), bottom: h.clamp(32, 8000) };
            let style = WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32);
            let _ = AdjustWindowRectExForDpi(&mut r, style, false, WINDOW_EX_STYLE(0), GetDpiForWindow(hwnd).max(96));
            self.busy.set(true);
            let _ = SetWindowPos(hwnd, None, 0, 0, r.right - r.left, r.bottom - r.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            self.busy.set(false);
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let p = GetWindowLongPtrW(h, GWLP_USERDATA) as *const Stage;
        if let Some(s) = p.as_ref() {
            match m {
                WM_CLOSE => {
                    // Закроет программа: сначала надо забрать у плагина настройки.
                    s.closed.set(true);
                    wake();
                    return LRESULT(0);
                }
                WM_SIZE if !s.busy.get() && !s.view.get().is_null() && w.0 as u32 != SIZE_MINIMIZED => {
                    let mut r = RECT::default();
                    if GetClientRect(h, &mut r).is_ok() {
                        let mut r = Rect { left: 0, top: 0, right: r.right, bottom: r.bottom };
                        let v = &**(s.view.get() as *const *const ViewV);
                        (v.on_size)(s.view.get(), &mut r);
                    }
                }
                WM_SETFOCUS => {
                    if let Ok(c) = GetWindow(h, GW_CHILD) {
                        let _ = SetFocus(Some(c));
                    }
                    return LRESULT(0);
                }
                _ => {}
            }
        }
        DefWindowProcW(h, m, w, l)
    }
}

const CLASS: PCWSTR = w!("TaktoniaPlugin");

fn register() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| unsafe {
        let c = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(None).map(Into::into).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0x001E_1C1C)),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&c);
    });
}

/// Главное окно программы: окна плагинов держатся над ним.
fn main_window() -> Option<HWND> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        unsafe {
            let mut t = [0u16; 32];
            let n = GetWindowTextW(h, &mut t) as usize;
            if IsWindowVisible(h).as_bool() && String::from_utf16_lossy(&t[..n]) == "Taktonia" {
                *(out.0 as *mut Option<HWND>) = Some(h);
                return BOOL(0);
            }
            BOOL(1)
        }
    }
    let mut out: Option<HWND> = None;
    unsafe {
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

pub struct Win {
    pub id: u32,
    stage: &'static Stage,
    view: Com<ViewV>,
    /// Окно не должно пережить плагин.
    _plug: Arc<Plug>,
}

impl Win {
    pub fn open(id: u32, plug: &Arc<Plug>, title: &str) -> Option<Self> {
        register();
        let view = plug.view()?;
        let v = view.v();
        let main = main_window();
        let grows = unsafe { (v.can_resize)(view.raw()) } == OK;
        let mut style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        if grows {
            style |= WS_THICKFRAME | WS_MAXIMIZEBOX;
        }
        let stage: &'static Stage =
            Box::leak(Box::new(Stage { v: &FRAME_V, hwnd: Cell::new(HWND::default()), view: Cell::new(std::ptr::null_mut()), closed: Cell::new(false), busy: Cell::new(false) }));
        unsafe {
            let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, &HSTRING::from(title), style, CW_USEDEFAULT, CW_USEDEFAULT, 640, 420, main, None, None, None).ok()?;
            stage.hwnd.set(hwnd);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, stage as *const Stage as isize);
            if let Some(s) = view.cast::<ScaleV>(&SCALE) {
                (s.v().set_scale)(s.raw(), GetDpiForWindow(hwnd).max(96) as f32 / 96.0);
            }
            (v.set_frame)(view.raw(), stage as *const Stage as Ptr);
            let size = || {
                let mut r = Rect::default();
                let ok = (v.size)(view.raw(), &mut r) == OK && r.right > r.left && r.bottom > r.top;
                ok.then_some((r.right - r.left, r.bottom - r.top))
            };
            let (w, h) = size().unwrap_or((640, 420));
            stage.fit(w, h);
            if (v.attached)(view.raw(), hwnd.0, HWND_TYPE.as_ptr()) != OK {
                (v.set_frame)(view.raw(), std::ptr::null_mut());
                let _ = DestroyWindow(hwnd);
                return None;
            }
            stage.view.set(view.raw());
            // Многие плагины узнают свой настоящий размер только сейчас.
            if let Some((a, b)) = size().filter(|x| *x != (w, h)) {
                stage.fit(a, b);
            }
            if let Some(m) = main {
                let (mut a, mut b) = (RECT::default(), RECT::default());
                if GetWindowRect(m, &mut a).is_ok() && GetWindowRect(hwnd, &mut b).is_ok() {
                    let x = a.left + (a.right - a.left - (b.right - b.left)) / 2;
                    let y = a.top + (a.bottom - a.top - (b.bottom - b.top)) / 2;
                    let _ = SetWindowPos(hwnd, None, x, y.max(a.top), 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
            if crate::quiet() {
                let _ = SetWindowPos(hwnd, None, -9000, 200, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            let _ = ShowWindow(hwnd, if crate::quiet() { SW_SHOWNOACTIVATE } else { SW_SHOWNORMAL });
        }
        Some(Self { id, stage, view, _plug: plug.clone() })
    }

    pub fn closed(&self) -> bool {
        self.stage.closed.get()
    }

    pub fn front(&self) {
        if crate::quiet() {
            return;
        }
        unsafe {
            let _ = ShowWindow(self.stage.hwnd.get(), SW_RESTORE);
            let _ = SetForegroundWindow(self.stage.hwnd.get());
        }
    }

    // Дальше только для самопроверки.

    /// Действие внутри окна: щелчок, правая кнопка, закрытие или новый размер.
    pub fn act(&self, what: &str, x: i32, y: i32) {
        unsafe {
            let h = self.stage.hwnd.get();
            let c = GetWindow(h, GW_CHILD).unwrap_or(h);
            let at = LPARAM((y << 16 | x) as isize);
            match what {
                "click" => drop(SendMessageW(c, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(at))),
                "menu" => drop(SendMessageW(c, WM_RBUTTONDOWN, Some(WPARAM(2)), Some(at))),
                "close" => drop(PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0))),
                "size" => drop(SetWindowPos(h, None, 0, 0, x, y, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE)),
                _ => println!("неизвестное действие {what}"),
            }
        }
    }

    /// Снимок того, что нарисовал плагин.
    pub fn shot(&self) -> Option<(usize, usize, Vec<u8>)> {
        use windows::Win32::Graphics::Gdi::*;
        unsafe {
            let c = GetWindow(self.stage.hwnd.get(), GW_CHILD).ok()?;
            let mut r = RECT::default();
            GetClientRect(c, &mut r).ok()?;
            let (w, h) = (r.right.max(1), r.bottom.max(1));
            let dc = GetDC(Some(c));
            let mem = CreateCompatibleDC(Some(dc));
            let bmp = CreateCompatibleBitmap(dc, w, h);
            let old = SelectObject(mem, bmp.into());
            let _ = BitBlt(mem, 0, 0, w, h, Some(dc), 0, 0, SRCCOPY);
            SelectObject(mem, old);
            let mut info = BITMAPINFO::default();
            info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
            let mut v = vec![0u8; (w * h * 4) as usize];
            GetDIBits(mem, bmp, 0, h as u32, Some(v.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            ReleaseDC(Some(c), dc);
            v.chunks_exact_mut(4).for_each(|p| {
                p.swap(0, 2);
                p[3] = 255;
            });
            Some((w as usize, h as usize, v))
        }
    }

    /// Номер окна и размер места внутри.
    pub fn look(&self) -> (isize, i32, i32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.stage.hwnd.get(), &mut r);
        }
        (self.stage.hwnd.get().0 as isize, r.right, r.bottom)
    }
}

impl Drop for Win {
    fn drop(&mut self) {
        unsafe {
            self.stage.view.set(std::ptr::null_mut());
            let v = self.view.v();
            (v.set_frame)(self.view.raw(), std::ptr::null_mut());
            (v.removed)(self.view.raw());
            let h = self.stage.hwnd.replace(HWND::default());
            SetWindowLongPtrW(h, GWLP_USERDATA, 0);
            let _ = DestroyWindow(h);
        }
    }
}
