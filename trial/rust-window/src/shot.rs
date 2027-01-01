//! The window's picture. On Windows this is app/screenshot_windows.go ported (PrintWindow, as the app does today);
//! elsewhere the trial asks a system tool, which the app has never done itself.
use tauri::WebviewWindow;

#[cfg(windows)]
pub fn capture(win: &WebviewWindow, path: &str) -> Result<(), String> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

    let h = HWND(win.hwnd().map_err(|e| e.to_string())?.0 as _);
    let mut r = RECT::default();
    unsafe {
        GetClientRect(h, &mut r).map_err(|e| e.to_string())?;
        let (w, ht) = (r.right - r.left, r.bottom - r.top);
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, ht);
        let old = SelectObject(mem, bmp.into());
        // PW_CLIENTONLY | PW_RENDERFULLCONTENT: includes what the GPU drew.
        let ok = PrintWindow(h, mem, PRINT_WINDOW_FLAGS(3)).as_bool();
        SelectObject(mem, old);
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -ht, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut buf = vec![0u8; (w * ht * 4) as usize];
        let n = GetDIBits(mem, bmp, 0, ht as u32, Some(buf.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if !ok || n == 0 {
            return Err("PrintWindow failed".into());
        }
        // A BMP file: no image library needed. CI turns it into PNG.
        let mut out = Vec::with_capacity(54 + buf.len());
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(54 + buf.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&(-ht).to_le_bytes());
        out.extend_from_slice(&[1, 0, 32, 0]);
        out.extend_from_slice(&[0; 24]);
        out.extend_from_slice(&buf);
        std::fs::write(format!("{path}.bmp"), out).map_err(|e| e.to_string())
    }
}

#[cfg(not(windows))]
pub fn capture(_win: &WebviewWindow, path: &str) -> Result<(), String> {
    let file = format!("{path}.png");
    let status = if cfg!(target_os = "macos") {
        std::process::Command::new("screencapture").args(["-x", &file]).status()
    } else {
        std::process::Command::new("import").args(["-window", "root", &file]).status()
    };
    match status {
        Ok(s) if s.success() => Ok(()),
        other => Err(format!("no picture: {other:?}")),
    }
}
