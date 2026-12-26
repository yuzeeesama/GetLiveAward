mod auth;
mod client;
mod errors;
mod logging;
mod models;
mod state;
mod storage;

use std::sync::Arc;

use tauri::{AppHandle, Manager, State};

use state::{AppState, SharedState};

fn main_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    app.get_webview_window("main")
        .ok_or_else(|| "主窗口不存在".to_string())
}

#[tauri::command]
async fn get_auth_status(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<models::AuthStatus, String> {
    state
        .inner()
        .get_auth_status(&app)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn create_qr_login(state: State<'_, SharedState>) -> Result<models::QrLoginPayload, String> {
    state
        .inner()
        .create_qr_login()
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn poll_qr_login(
    app: AppHandle,
    state: State<'_, SharedState>,
    qrcode_key: String,
) -> Result<models::QrPollResult, String> {
    state
        .inner()
        .poll_qr_login(&app, qrcode_key)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn logout(app: AppHandle, state: State<'_, SharedState>) -> Result<(), String> {
    state
        .inner()
        .logout(&app)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn start_tasks(
    app: AppHandle,
    state: State<'_, SharedState>,
    urls: Vec<String>,
) -> Result<Vec<models::TaskUpdate>, String> {
    let state = state.inner().clone();
    state
        .start_tasks(&app, urls)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn stop_tasks(app: AppHandle, state: State<'_, SharedState>) -> Result<(), String> {
    state
        .inner()
        .stop_tasks(&app)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn retry_task(
    app: AppHandle,
    state: State<'_, SharedState>,
    id: u64,
    url: String,
) -> Result<models::TaskUpdate, String> {
    let state = state.inner().clone();
    state
        .retry_task(&app, id, url)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
fn set_always_on_top(
    app: AppHandle,
    state: State<'_, SharedState>,
    on: bool,
) -> Result<bool, String> {
    state.inner().set_always_on_top(&app, on)
}

#[tauri::command]
fn open_data_dir(state: State<'_, SharedState>) -> Result<(), String> {
    state.inner().open_data_dir()
}

#[tauri::command]
fn resize_window(app: AppHandle, width: f64, height: f64) -> Result<(), String> {
    let window = main_window(&app)?;
    let width = width.clamp(280.0, 340.0);
    let height = height.clamp(120.0, 1000.0);
    window
        .set_size(tauri::LogicalSize::new(width, height))
        .map_err(|err| err.to_string())
}

#[tauri::command]
fn show_window(app: AppHandle) -> Result<(), String> {
    let window = main_window(&app)?;
    window.show().map_err(|err| err.to_string())?;
    let _ = window.set_focus();
    Ok(())
}

#[tauri::command]
fn window_minimize(app: AppHandle) -> Result<(), String> {
    main_window(&app)?.minimize().map_err(|err| err.to_string())
}

#[tauri::command]
fn window_close(app: AppHandle) -> Result<(), String> {
    main_window(&app)?.close().map_err(|err| err.to_string())
}

#[tauri::command]
fn start_window_drag(app: AppHandle) -> Result<(), String> {
    main_window(&app)?
        .start_dragging()
        .map_err(|err| err.to_string())
}

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let paths = storage::Paths::resolve();
            paths.ensure()?;
            app.manage(Arc::new(AppState::new(paths)) as SharedState);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_auth_status,
            create_qr_login,
            poll_qr_login,
            logout,
            start_tasks,
            stop_tasks,
            retry_task,
            set_always_on_top,
            open_data_dir,
            resize_window,
            show_window,
            window_minimize,
            window_close,
            start_window_drag
        ])
        .run(tauri::generate_context!())
        .expect("error while running GetLiveAward");
}
