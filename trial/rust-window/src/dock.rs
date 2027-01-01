//! Dock to side (app/dock.go) and its Win32 half (app/dock_windows.go), ported.
use std::sync::Mutex;
use tauri::{LogicalSize, Size, WebviewWindow};

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

const DOCK_WIDTH: f64 = 360.0;

#[derive(Default)]
pub struct Dock(pub Mutex<Option<(String, Rect, bool)>>); // side, the full window, maximised

impl Dock {
    pub fn dock(&self, win: &WebviewWindow, side: &str) -> Result<(), String> {
        if side != "left" && side != "right" {
            return Err("dock side must be left or right".into());
        }
        let mut st = self.0.lock().unwrap();
        let (area, scale) = platform::work_area(win)?;
        if st.is_none() {
            let max = win.is_maximized().map_err(e)?;
            if max {
                win.unmaximize().map_err(e)?;
                // macOS animates this, and a size set meanwhile is lost.
                #[cfg(target_os = "macos")]
                std::thread::sleep(std::time::Duration::from_millis(600));
            }
            println!("TOUR dock: window was maximised: {max}");
            *st = Some((side.into(), platform::bounds(win)?, max));
        }
        let w = ((DOCK_WIDTH * scale + 0.5) as i32).min(area.w);
        let x = if side == "right" { area.x + area.w - w } else { area.x };
        win.set_always_on_top(true).map_err(e)?;
        win.set_min_size(Some(Size::Logical(LogicalSize::new(300.0, 360.0)))).map_err(e)?;
        platform::place(win, Rect { x, y: area.y, w, h: area.h })?;
        st.as_mut().unwrap().0 = side.into();
        Ok(())
    }

    pub fn undock(&self, win: &WebviewWindow) -> Result<(), String> {
        let Some((_, full, max)) = self.0.lock().unwrap().take() else { return Ok(()) };
        win.set_min_size(Some(Size::Logical(LogicalSize::new(420.0, 360.0)))).map_err(e)?;
        platform::place(win, full)?;
        if max {
            win.maximize().map_err(e)?;
        }
        win.set_always_on_top(false).map_err(e)
    }

    pub fn side(&self) -> String {
        self.0.lock().unwrap().as_ref().map(|s| s.0.clone()).unwrap_or_default()
    }
}

fn e(err: tauri::Error) -> String {
    err.to_string()
}

#[cfg(windows)]
pub mod platform {
    use super::Rect;
    use tauri::WebviewWindow;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};

    fn hwnd(win: &WebviewWindow) -> Result<HWND, String> {
        Ok(HWND(win.hwnd().map_err(super::e)?.0 as _))
    }

    pub fn work_area(win: &WebviewWindow) -> Result<(Rect, f64), String> {
        let h = hwnd(win)?;
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            if !GetMonitorInfoW(mon, &mut info).as_bool() {
                return Err("the monitor's size could not be read".into());
            }
            let r = info.rcWork;
            Ok((Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }, GetDpiForWindow(h) as f64 / 96.0))
        }
    }

    /// The window rectangle and how far it reaches past the visible frame (the invisible resize borders).
    fn borders(h: HWND) -> (RECT, i32, i32, i32, i32) {
        let (mut outer, mut frame) = (RECT::default(), RECT::default());
        unsafe {
            let _ = GetWindowRect(h, &mut outer);
            let size = std::mem::size_of::<RECT>() as u32;
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut frame as *mut _ as *mut _, size).is_ok() {
                return (outer, frame.left - outer.left, frame.top - outer.top, outer.right - frame.right, outer.bottom - frame.bottom);
            }
        }
        (outer, 0, 0, 0, 0)
    }

    pub fn bounds(win: &WebviewWindow) -> Result<Rect, String> {
        let (o, l, t, r, b) = borders(hwnd(win)?);
        Ok(Rect { x: o.left + l, y: o.top + t, w: o.right - o.left - l - r, h: o.bottom - o.top - t - b })
    }

    pub fn place(win: &WebviewWindow, to: Rect) -> Result<(), String> {
        let h = hwnd(win)?;
        let (_, l, t, r, b) = borders(h);
        unsafe { SetWindowPos(h, None, to.x - l, to.y - t, to.w + l + r, to.h + t + b, SWP_NOZORDER | SWP_NOACTIVATE) }.map_err(|e| e.to_string())
    }
}

#[cfg(not(windows))]
pub mod platform {
    use super::{e, Rect};
    use tauri::{PhysicalPosition, PhysicalSize, WebviewWindow};

    pub fn work_area(win: &WebviewWindow) -> Result<(Rect, f64), String> {
        let m = win.current_monitor().map_err(e)?.ok_or("the window's monitor was not found")?;
        let a = m.work_area();
        Ok((Rect { x: a.position.x, y: a.position.y, w: a.size.width as i32, h: a.size.height as i32 }, m.scale_factor()))
    }

    pub fn bounds(win: &WebviewWindow) -> Result<Rect, String> {
        let (p, s) = (win.outer_position().map_err(e)?, win.inner_size().map_err(e)?);
        Ok(Rect { x: p.x, y: p.y, w: s.width as i32, h: s.height as i32 })
    }

    pub fn place(win: &WebviewWindow, r: Rect) -> Result<(), String> {
        win.set_size(PhysicalSize::new(r.w as u32, r.h as u32)).map_err(e)?;
        win.set_position(PhysicalPosition::new(r.x, r.y)).map_err(e)
    }
}
