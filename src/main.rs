#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod api;
mod app_state;
mod config;
mod db;
mod media;

use std::path::Path;
use std::sync::mpsc;
use chrono::{DateTime, Duration, Local, NaiveDateTime, TimeZone};
use serde::{Deserialize, Serialize};
use tao::{
    dpi::{LogicalPosition, LogicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::{Icon, WindowBuilder},
};
use tracing_subscriber::EnvFilter;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
};
use wry::{WebContext, WebViewBuilder};

use crate::app_state::AppState;
use crate::config::AppConfig;
use crate::db::queries;
use crate::media::thumbnail;

const APP_TITLE: &str = "Project Gallery One";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct WindowState {
    #[serde(default = "default_width")]
    width: u32,
    #[serde(default = "default_height")]
    height: u32,
    #[serde(default)]
    x: Option<i32>,
    #[serde(default)]
    y: Option<i32>,
    #[serde(default = "default_maximized")]
    maximized: bool,
}

fn default_width() -> u32 {
    1400
}
fn default_height() -> u32 {
    900
}
fn default_maximized() -> bool {
    true
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: default_width(),
            height: default_height(),
            x: None,
            y: None,
            maximized: default_maximized(),
        }
    }
}

fn load_window_state(path: &Path) -> WindowState {
    if let Ok(raw) = std::fs::read_to_string(path) {
        if let Ok(mut ws) = serde_json::from_str::<WindowState>(&raw) {
            ws.width = ws.width.clamp(600, 7680);
            ws.height = ws.height.clamp(400, 4320);
            return ws;
        }
    }
    WindowState::default()
}

fn save_window_state(path: &Path, ws: &WindowState) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if let Ok(bytes) = serde_json::to_vec(ws) {
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

fn try_focus_existing_instance() -> bool {
    let mut wide: Vec<u16> = APP_TITLE.encode_utf16().collect();
    wide.push(0);
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
            return true;
        }
    }
    false
}

fn parse_trashed_timestamp(raw: &str) -> Option<DateTime<Local>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw.trim()) {
        return Some(dt.with_timezone(&Local));
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(raw.trim(), "%Y-%m-%d %H:%M:%S") {
        return Local.from_local_datetime(&ndt).single();
    }
    None
}

fn cleanup_expired_trash(state: &AppState) {
    let Ok(conn) = state.db_pool.get() else {
        return;
    };
    let rows: Vec<(String, String)> = conn
        .prepare("SELECT path, trashed_at FROM photos WHERE trashed_at IS NOT NULL")
        .ok()
        .map(|mut stmt| {
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .collect()
        })
        .unwrap_or_default();

    if rows.is_empty() {
        return;
    }

    let cutoff = Local::now() - Duration::days(30);
    let mut expired = 0usize;

    for (path, trashed_at) in rows {
        let Some(ts) = parse_trashed_timestamp(&trashed_at) else {
            continue;
        };
        if ts >= cutoff {
            continue;
        }

        let src = Path::new(&path);
        let file_hash = thumbnail::md5_hex(path.as_bytes());
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e))
            .unwrap_or_default();
        let trash_file = state.config.trash_dir.join(format!("{}{}", file_hash, ext));

        if trash_file.exists() {
            let _ = trash::delete(&trash_file);
        } else if src.exists() {
            let _ = trash::delete(src);
        }

        if queries::completely_delete_photo_data(
            &conn,
            &path,
            &state.config.thumbnails_dir,
            &state.config.faces_dir,
        )
        .is_ok()
        {
            expired += 1;
        }
    }

    if expired > 0 {
        tracing::info!("Purged {} expired trash item(s) older than 30 days.", expired);
    }
}

fn spawn_backend_server(state: AppState, allow_fallback_port: bool) -> u16 {
    let (tx, rx) = mpsc::channel::<u16>();

    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Failed to create Tokio runtime");

        rt.block_on(async move {
            // Periodic background task: release CLIP model after 300s inactivity
            let state_reaper = state.clone();
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
                loop {
                    interval.tick().await;
                    state_reaper.maybe_unload_idle_clip();
                }
            });

            let app = api::build_router(state.clone());
            let preferred_addr = format!("127.0.0.1:{}", state.config.port);
            let listener = match tokio::net::TcpListener::bind(&preferred_addr).await {
                Ok(l) => l,
                Err(e) => {
                    if allow_fallback_port {
                        tracing::warn!(
                            "Port {} busy ({}); binding ephemeral localhost port.",
                            state.config.port,
                            e
                        );
                        tokio::net::TcpListener::bind("127.0.0.1:0")
                            .await
                            .expect("Failed to bind ephemeral localhost port")
                    } else {
                        panic!("Failed to bind {}: {}", preferred_addr, e);
                    }
                }
            };

            let actual_port = listener.local_addr().unwrap().port();
            tracing::info!("Project Gallery One backend listening on http://127.0.0.1:{}", actual_port);
            let _ = tx.send(actual_port);

            if let Err(e) = axum::serve(listener, app).await {
                tracing::error!("HTTP server exited with error: {}", e);
            }
        });
    });

    rx.recv().expect("Backend server failed to report listening port")
}

fn load_window_icon(static_dir: &Path) -> Option<Icon> {
    for rel in ["icons/icon-192.png", "icons/logo.png", "favicon.ico"] {
        let p = static_dir.join(rel);
        if p.exists() {
            if let Ok(img) = image::open(&p) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                if let Ok(icon) = Icon::from_rgba(rgba.into_raw(), w, h) {
                    return Some(icon);
                }
            }
        }
    }
    None
}

fn main() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,nom_exif=warn,ort=error"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let headless = std::env::args().any(|a| a == "--headless");
    if !headless && try_focus_existing_instance() {
        tracing::info!("Focused existing Project Gallery One window.");
        return;
    }

    let mut config = AppConfig::new();
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--port") {
        if let Some(Ok(p)) = args.get(pos + 1).map(|s| s.parse::<u16>()) {
            config.port = p;
        }
    }
    let db_pool = db::create_pool(&config.db_path).expect("Failed to initialize SQLite pool");
    let app_state = AppState::new(config.clone(), db_pool);

    cleanup_expired_trash(&app_state);

    let bound_port = spawn_backend_server(app_state, !headless);
    let url = format!("http://127.0.0.1:{}", bound_port);

    if headless {
        tracing::info!("Running in headless server mode at {}", url);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }

    let initial_ws = load_window_state(&config.window_state_path);
    let event_loop = EventLoop::new();

    let mut wb = WindowBuilder::new()
        .with_title(APP_TITLE)
        .with_window_icon(load_window_icon(&config.static_dir))
        .with_inner_size(LogicalSize::new(
            initial_ws.width as f64,
            initial_ws.height as f64,
        ))
        .with_maximized(initial_ws.maximized);

    if let (Some(x), Some(y)) = (initial_ws.x, initial_ws.y) {
        if (-500..=10000).contains(&x) && (-100..=10000).contains(&y) {
            wb = wb.with_position(LogicalPosition::new(x as f64, y as f64));
        }
    }

    let window = wb.build(&event_loop).expect("Failed to create desktop window");

    let mut web_context = WebContext::new(Some(config.webview_data_dir.clone()));
    let _webview = WebViewBuilder::new(&window)
        .with_web_context(&mut web_context)
        .with_background_color((11, 12, 14, 255))
        .with_url(&url)
        .with_autoplay(true)
        .with_clipboard(true)
        .with_devtools(true)
        .build()
        .expect("Failed to create WebView2 instance");

    let state_file = config.window_state_path.clone();
    let mut tracked_ws = initial_ws;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } => {
                if !window.is_maximized() && !window.is_minimized() {
                    let logical = size.to_logical::<u32>(window.scale_factor());
                    if logical.width >= 300 && logical.height >= 200 {
                        tracked_ws.width = logical.width;
                        tracked_ws.height = logical.height;
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::Moved(pos),
                ..
            } => {
                if !window.is_maximized() && !window.is_minimized() {
                    let logical = pos.to_logical::<i32>(window.scale_factor());
                    if logical.x > -30000 && logical.y > -30000 {
                        tracked_ws.x = Some(logical.x);
                        tracked_ws.y = Some(logical.y);
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                tracked_ws.maximized = window.is_maximized();
                if !tracked_ws.maximized && !window.is_minimized() {
                    let sf = window.scale_factor();
                    let sz = window.inner_size().to_logical::<u32>(sf);
                    if sz.width >= 300 && sz.height >= 200 {
                        tracked_ws.width = sz.width;
                        tracked_ws.height = sz.height;
                    }
                    if let Ok(pos) = window.outer_position() {
                        let lp = pos.to_logical::<i32>(sf);
                        if lp.x > -30000 && lp.y > -30000 {
                            tracked_ws.x = Some(lp.x);
                            tracked_ws.y = Some(lp.y);
                        }
                    }
                }
                save_window_state(&state_file, &tracked_ws);
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
