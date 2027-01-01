//! Trial: today's interface in a Tauri window. Not the app; see README.md.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod bridge;
mod dock;
mod shot;

use include_dir::{include_dir, Dir};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

/// The interface exactly as the app embeds it.
static DIST: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../frontend/dist");

#[tauri::command]
async fn run(bridge: State<'_, Arc<bridge::Bridge>>, id: String, params: String) -> Result<String, String> {
    let b = bridge.inner().clone();
    tauri::async_runtime::spawn_blocking(move || b.run(&id, &params)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn pick(win: WebviewWindow, kind: String, title: String, name: String, format: String) -> Vec<String> {
    let mut d = win.dialog().file().set_title(title).set_parent(&win);
    let paths = match kind.as_str() {
        "files" => d.blocking_pick_files().unwrap_or_default(),
        "folder" => d.blocking_pick_folder().into_iter().collect(),
        "save" => {
            d = d.set_file_name(name).add_filter(format.clone(), &[format.as_str()]);
            d.blocking_save_file().into_iter().collect()
        }
        _ => d.blocking_pick_file().into_iter().collect(),
    };
    paths.into_iter().map(|p| p.to_string()).collect()
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    open::that(url).map_err(|e| e.to_string())
}

#[tauri::command]
async fn dock(win: WebviewWindow, d: State<'_, dock::Dock>, side: String) -> Result<(), String> {
    d.dock(&win, &side)
}
#[tauri::command]
fn undock(win: WebviewWindow, d: State<'_, dock::Dock>) -> Result<(), String> {
    d.undock(&win)
}
#[tauri::command]
fn docked(d: State<'_, dock::Dock>) -> String {
    d.side()
}
#[tauri::command]
fn set_on_top(win: WebviewWindow, on: bool) -> Result<(), String> {
    win.set_always_on_top(on).map_err(|e| e.to_string())
}
#[tauri::command]
fn fullscreen(win: WebviewWindow, on: bool) -> Result<(), String> {
    win.set_fullscreen(on).map_err(|e| e.to_string())
}

// The three below exist only for the trial's scripted tour.
#[tauri::command]
fn report(text: String) {
    use std::io::Write;
    let line = format!("TOUR {text}\n");
    let _ = std::io::stdout().write_all(line.as_bytes());
    if let Some(dir) = std::env::var_os("GLOSSA_TRIAL_OUT") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(PathBuf::from(dir).join("report.txt")) {
            let _ = f.write_all(line.as_bytes());
        }
    }
}
#[tauri::command]
fn shot(win: WebviewWindow, name: String) -> Result<String, String> {
    let dir = PathBuf::from(std::env::var_os("GLOSSA_TRIAL_OUT").ok_or("set GLOSSA_TRIAL_OUT")?);
    shot::capture(&win, &dir.join(&name).to_string_lossy())?;
    let (area, scale) = dock::platform::work_area(&win)?;
    Ok(format!("window {:?}, work area {:?}, scale {scale}", dock::platform::bounds(&win)?, area))
}
#[tauri::command]
fn quit(app: tauri::AppHandle) {
    app.exit(0)
}

/// Where the Wails app's web view keeps what the interface saved, so the new window reads the same files.
fn web_data() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("GLOSSA_TRIAL_WEBDATA") {
        return Some(p.into());
    }
    if cfg!(windows) {
        // go-webview2's default: %APPDATA%\<exe name>.
        let exe = std::env::current_exe().ok()?;
        Some(PathBuf::from(std::env::var_os("APPDATA")?).join(exe.file_name()?))
    } else if cfg!(target_os = "linux") {
        // WebKitGTK's default context: ~/.local/share/<program name>.
        let exe = std::env::current_exe().ok()?;
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))?;
        Some(data.join(exe.file_name()?))
    } else {
        None // macOS keys WebKit's storage by bundle id, which is the same
    }
}

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "json" => "application/json",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

#[cfg(target_os = "linux")]
fn enable_spell_checking(win: &WebviewWindow) {
    use webkit2gtk::{WebContextExt, WebViewExt};
    let lang = std::env::var("LANG").ok().and_then(|l| l.split('.').next().map(str::to_owned)).filter(|l| l.len() > 1 && l != "POSIX").unwrap_or_else(|| "en_US".into());
    let _ = win.with_webview(move |w| {
        if let Some(ctx) = w.inner().context() {
            ctx.set_spell_checking_languages(&[&lang]);
            ctx.set_spell_checking_enabled(true);
        }
    });
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(dock::Dock::default())
        // The same name Wails serves the interface under, so the page keeps its origin: wails://wails on macOS and
        // Linux, http://wails.localhost on Windows. Saved interface settings are filed under that origin.
        .register_uri_scheme_protocol("wails", |_ctx, req| {
            let path = req.uri().path().trim_start_matches('/');
            let path = if path.is_empty() { "index.html" } else { path };
            let (status, body) = match DIST.get_file(path) {
                Some(f) => (200, f.contents().to_vec()),
                None => (404, Vec::new()),
            };
            tauri::http::Response::builder().status(status).header("content-type", mime(path)).body(body).unwrap()
        })
        .invoke_handler(tauri::generate_handler![run, pick, open_url, dock, undock, docked, set_on_top, fullscreen, report, shot, quit])
        .setup(|app| {
            let handle = app.handle().clone();
            let bridge = bridge::Bridge::start(move |name, data| {
                if let Some(w) = handle.get_webview_window("main") {
                    let _ = w.eval(format!("window.__trialEmit?.({}, {data})", serde_json::Value::from(name)));
                }
            })?;
            app.manage(Arc::new(bridge));
            let tour = std::env::var("GLOSSA_TRIAL_TOUR").ok().map(std::fs::read_to_string).transpose()?;
            let url = tauri::Url::parse(if cfg!(windows) { "http://wails.localhost/" } else { "wails://wails/" })?;
            let mut b = WebviewWindowBuilder::new(app, "main", WebviewUrl::CustomProtocol(url))
                .title("OpenGlossa")
                .inner_size(1200.0, 800.0)
                .min_inner_size(420.0, 360.0)
                .initialization_script(include_str!("shim.js"))
                .on_page_load(move |w, p| {
                    if p.event() == tauri::webview::PageLoadEvent::Finished {
                        if let Some(t) = &tour {
                            let _ = w.eval(t);
                        }
                    }
                });
            if let Some(dir) = web_data() {
                b = b.data_directory(dir);
            }
            let win = b.build()?;
            #[cfg(target_os = "linux")]
            enable_spell_checking(&win);
            let drop = win.clone();
            win.on_window_event(move |e| {
                if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = e {
                    let _ = drop.eval(format!("window.__trialEmit?.('files:dropped', {})", serde_json::json!(paths)));
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the window could not start");
}
