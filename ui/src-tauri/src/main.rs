#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use agentmutex_core::Settings;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use agentmutex_ui::engine::{Engine, Mode, Snapshot, request_exit};
use agentmutex_ui::preferences::{self, Preferences};
struct State
{
    engine: Arc<Engine>,
    prefs: Arc<Mutex<Preferences>>,
    prefs_save: Arc<Mutex<()>>,
    prefs_path: PathBuf,
    prefs_error: Mutex<Option<String>>,
}
fn settings() -> Result<Settings, String>
{
    if cfg!(debug_assertions) && std::env::var_os("AGENTMUTEX_TEST_ROOT").is_none()
    {
        return Err("Debug builds require AGENTMUTEX_TEST_ROOT and explicit fixture paths".into());
    }
    match agentmutex_ui::parse_paths(
        std::env::args_os().skip(1),
        std::env::var_os("AGENTMUTEX_LOCK_PATH"),
        std::env::var_os("AGENTMUTEX_QUEUE_DIR"),
    )?
    {
        (Some(a), Some(b)) => Ok(Settings::new(a, b)),
        (None, None) => Settings::legacy().map_err(|e| e.to_string()),
        _ => Err("lock path and queue directory must be supplied together".into()),
    }
}
#[tauri::command]
async fn snapshot(state: tauri::State<'_, State>) -> Result<Snapshot, String>
{
    let p = state.prefs.lock().map_err(|e| e.to_string())?.clone();
    let engine = state.engine.clone();
    let prefs_error = state.prefs_error.lock().map_err(|e| e.to_string())?.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut snapshot = engine.snapshot(p.topmost, p.notify)?;
        if snapshot.error.is_none()
        {
            snapshot.error = prefs_error;
        }
        Ok(snapshot)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn reserve(state: tauri::State<'_, State>) -> Result<(), String>
{
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.reserve())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn cancel(state: tauri::State<'_, State>) -> Result<(), String>
{
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.stop())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn release(state: tauri::State<'_, State>) -> Result<(), String>
{
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.stop())
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn preferences(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    topmost: bool,
    notify: bool,
) -> Result<(), String>
{
    if let Some(w) = app.get_webview_window("main")
    {
        w.set_always_on_top(topmost).map_err(|e| e.to_string())?;
    }
    {
        let mut p = state.prefs.lock().map_err(|e| e.to_string())?;
        p.topmost = topmost;
        p.notify = notify;
    }
    let path = state.prefs_path.clone();
    let active = state.prefs.clone();
    let save_lock = state.prefs_save.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let _save = save_lock.lock().map_err(|e| e.to_string())?;
        let p = active.lock().map_err(|e| e.to_string())?.clone();
        preferences::save(&path, &p)
    })
    .await
    .map_err(|e| e.to_string())?;
    *state.prefs_error.lock().map_err(|e| e.to_string())? = result.as_ref().err().cloned();
    result
}
#[tauri::command]
fn resize_to_content(window: tauri::WebviewWindow, height: f64) -> Result<(), String>
{
    if !height.is_finite() || !(1.0..=10000.0).contains(&height)
    {
        return Err("Invalid content height".into());
    }
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let inner = window.inner_size().map_err(|e| e.to_string())?;
    let outer = window.outer_size().map_err(|e| e.to_string())?;
    let frame = outer.height.saturating_sub(inner.height);
    let max_height = window
        .current_monitor()
        .map_err(|e| e.to_string())?
        .map(|m| m.work_area().size.height.saturating_sub(frame))
        .unwrap_or(u32::MAX);
    let desired = ((height * scale).ceil() as u32).min(max_height);
    if desired.abs_diff(inner.height) > 1
    {
        window
            .set_size(tauri::PhysicalSize::new(inner.width, desired))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
#[tauri::command]
async fn open_repository() -> Result<(), String>
{
    tauri::async_runtime::spawn_blocking(agentmutex_ui::open_repository)
        .await
        .map_err(|e| e.to_string())?
}
fn exit_and_release(app: &tauri::AppHandle)
{
    let engine = app.state::<State>().engine.clone();
    let app = app.clone();
    request_exit(engine, Duration::from_secs(2), move || app.exit(0));
}
#[cfg(debug_assertions)]
#[tauri::command]
fn fixture_exit(app: tauri::AppHandle) -> Result<(), String>
{
    if std::env::var_os("AGENTMUTEX_TEST_ROOT").is_none()
    {
        return Err("Fixture exit requires AGENTMUTEX_TEST_ROOT".into());
    }
    exit_and_release(&app);
    Ok(())
}
fn show(app: &tauri::AppHandle)
{
    if let Some(w) = app.get_webview_window("main")
    {
        if let (Ok(position), Ok(size), Ok(monitors)) =
            (w.outer_position(), w.outer_size(), w.available_monitors())
        {
            let monitor = monitors
                .iter()
                .find(|m| {
                    let area = m.work_area();
                    let right = i64::from(area.position.x) + i64::from(area.size.width);
                    let bottom = i64::from(area.position.y) + i64::from(area.size.height);
                    i64::from(position.x) < right
                        && i64::from(position.x) + i64::from(size.width)
                            > i64::from(area.position.x)
                        && i64::from(position.y) < bottom
                        && i64::from(position.y) + i64::from(size.height)
                            > i64::from(area.position.y)
                })
                .or_else(|| monitors.first());
            if let Some(monitor) = monitor
            {
                let area = monitor.work_area();
                let max_x = i64::from(area.position.x)
                    + i64::from(area.size.width.saturating_sub(size.width));
                let max_y = i64::from(area.position.y)
                    + i64::from(area.size.height.saturating_sub(size.height));
                let x = i64::from(position.x).clamp(i64::from(area.position.x), max_x) as i32;
                let y = i64::from(position.y).clamp(i64::from(area.position.y), max_y) as i32;
                let _ = w.set_position(tauri::PhysicalPosition::new(x, y));
            }
        }
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}
fn main()
{
    let settings = settings().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2)
    });
    let fixture_root = std::env::var_os("AGENTMUTEX_TEST_ROOT").map(|root| {
        std::fs::canonicalize(root).unwrap_or_else(|e| {
            eprintln!("invalid fixture root: {e}");
            std::process::exit(2)
        })
    });
    let mut context = tauri::generate_context!();
    let mut window_state = tauri_plugin_window_state::Builder::default()
        .with_state_flags(tauri_plugin_window_state::StateFlags::POSITION);
    if let Some(root) = &fixture_root
    {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        root.hash(&mut hash);
        context.config_mut().identifier = format!("org.agentmutex.fixture.{:016x}", hash.finish());
        window_state = window_state.with_filename(
            root.join("window-state.json")
                .to_string_lossy()
                .into_owned(),
        );
    }
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(window_state.build())
        .plugin(tauri_plugin_notification::init())
        .setup(move |app| {
            let prefs_path = match std::env::var_os("AGENTMUTEX_TEST_ROOT")
            {
                Some(root) => PathBuf::from(root).join("preferences.json"),
                None => app.path().app_config_dir()?.join("preferences.json"),
            };
            let (prefs, prefs_error) = match preferences::load(&prefs_path)
            {
                Ok(p) => (p, None),
                Err(e) => (Preferences::default(), Some(e)),
            };
            if let Some(w) = app.get_webview_window("main")
            {
                w.set_always_on_top(prefs.topmost)?;
            }
            app.manage(State {
                engine: Arc::new(Engine::with_grant_callback(settings, {
                    let handle = app.handle().clone();
                    move || {
                        let state = handle.state::<State>();
                        if state.prefs.lock().map(|p| p.notify).unwrap_or(false)
                        {
                            let visible = handle.get_webview_window("main").is_some_and(|w| {
                                w.is_visible().unwrap_or(false)
                                    && !w.is_minimized().unwrap_or(false)
                            });
                            if visible
                            {
                                let _ = handle.emit("grant", ());
                            }
                            else
                            {
                                let _ = handle
                                    .notification()
                                    .builder()
                                    .silent()
                                    .title("AgentMutex")
                                    .body("Lock granted. The PC is reserved for you.")
                                    .show();
                            }
                        }
                    }
                })),
                prefs: Arc::new(Mutex::new(prefs)),
                prefs_save: Arc::new(Mutex::new(())),
                prefs_path,
                prefs_error: Mutex::new(prefs_error),
            });
            let version = tauri::menu::MenuItem::with_id(
                app,
                "version",
                format!("AgentMutex {}", agentmutex_ui::VERSION),
                false,
                None::<&str>,
            )?;
            let open =
                tauri::menu::MenuItem::with_id(app, "open", "Open AgentMutex", true, None::<&str>)?;
            let exit = tauri::menu::MenuItem::with_id(
                app,
                "exit",
                "Exit and release",
                true,
                None::<&str>,
            )?;
            let menu = tauri::menu::Menu::with_items(app, &[&version, &open, &exit])?;
            tauri::tray::TrayIconBuilder::with_id("tray")
                .icon(
                    app.default_window_icon()
                        .ok_or("Missing default window icon")?
                        .clone(),
                )
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref()
                {
                    "open" => show(app),
                    "exit" =>
                    {
                        exit_and_release(app);
                    }
                    _ => (),
                })
                .on_tray_icon_event(|tray, event| {
                    if let tauri::tray::TrayIconEvent::Click {
                        button: tauri::tray::MouseButton::Left,
                        button_state: tauri::tray::MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show(tray.app_handle());
                    }
                })
                .build(app)?;
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                loop
                {
                    let state = handle.state::<State>();
                    let p = match state.prefs.lock()
                    {
                        Ok(p) => p.clone(),
                        Err(_) =>
                        {
                            let _ = handle.emit("snapshot-error", "Could not read preferences.");
                            std::thread::sleep(Duration::from_secs(1));
                            continue;
                        }
                    };
                    if let Ok(mut s) = state.engine.snapshot(p.topmost, p.notify)
                    {
                        if s.error.is_none()
                        {
                            s.error = state.prefs_error.lock().ok().and_then(|e| e.clone());
                        }
                        let _ = handle.emit("snapshot", &s);
                        if let Some(tray) = handle.tray_by_id("tray")
                        {
                            let bytes: &[u8] = match s.mode
                            {
                                Mode::Held => include_bytes!("../tray/held/32x32.png"),
                                Mode::Waiting => include_bytes!("../tray/waiting/32x32.png"),
                                Mode::Idle if s.status == "free" =>
                                {
                                    include_bytes!("../tray/available/32x32.png")
                                }
                                _ => include_bytes!("../tray/busy/32x32.png"),
                            };
                            if let Ok(icon) = tauri::image::Image::from_bytes(bytes)
                            {
                                let _ = tray.set_icon(Some(icon));
                            }
                            let _ = tray.set_tooltip(Some(format!(
                                "AgentMutex | {} | {}",
                                match s.mode
                                {
                                    Mode::Held => "Locked for you",
                                    Mode::Waiting => "Waiting",
                                    Mode::Idle if s.status == "free" => "Available",
                                    _ => s.busy_title(),
                                },
                                s.owners()
                            )));
                        }
                    }
                    else
                    {
                        let _ =
                            handle.emit("snapshot-error", "Could not read lock status or queue.");
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| match event
        {
            tauri::WindowEvent::CloseRequested { api, .. } =>
            {
                api.prevent_close();
                let _ = window.hide();
            }
            tauri::WindowEvent::Resized(_) if window.is_minimized().unwrap_or(false) =>
            {
                let _ = window.hide();
            }
            _ => (),
        });
    #[cfg(debug_assertions)]
    let builder = builder.invoke_handler(tauri::generate_handler![
        snapshot,
        reserve,
        cancel,
        release,
        preferences,
        resize_to_content,
        open_repository,
        fixture_exit
    ]);
    #[cfg(not(debug_assertions))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        snapshot,
        reserve,
        cancel,
        release,
        preferences,
        resize_to_content,
        open_repository
    ]);
    builder.run(context).expect("error running AgentMutex");
}
